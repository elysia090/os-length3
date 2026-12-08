#include "wasm.h"

/* REP MOVS reads each *original element at that step*, not the original
   range. Two overlapping buffers therefore do not always mean memmove.
   In this unshared synchronous process there is no observer inside a fully
   permission-checked chunk. Only chunk boundaries can fault. */
enum { MODE, SHIFT, WIDTH, BACK, SRC, DST, COUNT, BYTES, DIST, DONE, TAKE, S, D, DELTA };
enum { RSI = 6, RDI = 7, RCX = 1, FLAGS = 16 };
enum { ADD=0x6a, SUB=0x6b, AND=0x71, SHL=0x74, SHR=0x76, LT=0x49,
       GE=0x4f, ELSE=0x05, SELECT=0x1b, LOOP=0x03, VOID=0x40, BR_IF=0x0d };

static void get(Writer *w, unsigned l) { op_index(w,LOCAL_GET,l); }
static void set(Writer *w, unsigned l) { op_index(w,LOCAL_SET,l); }
static void copy(Writer *w) { op_index(w,0xfc,10); uleb(w,0); uleb(w,0); }
static void min_local(Writer *w, unsigned a, unsigned b) {
    get(w,a); get(w,b); get(w,a); get(w,b); byte(w,LT); byte(w,SELECT);
}

static void lookup(Writer *w, unsigned fn, unsigned reg, unsigned packed) {
    op_index(w,GET,reg);
    if (reg==RSI) { get(w,DELTA); byte(w,I64_ADD); } /* Source FS displacement, or zero. */
    get(w,WIDTH); byte(w,I64_FROM_BOOL); get(w,BACK); i32(w,reg==RSI?4:2); op_index(w,0x10,fn);
    op_index(w,0x22,packed); byte(w,I64_EQZ); begin_if(w); byte(w,0); byte(w,END);
}
static void first_offset(Writer *w, unsigned packed, unsigned dest) {
    /* For DF=1 the first guest element lies at the high end. Convert once
       to the ascending physical range [base,base+bytes) for this chunk. */
    get(w,packed); byte(w,I32_WRAP);
    get(w,BYTES); get(w,WIDTH); byte(w,SUB); i32(w,0); get(w,BACK); byte(w,SELECT);
    byte(w,SUB); set(w,dest);
}
static void size_bound(Writer *w, unsigned packed, unsigned dest) {
    get(w,packed); i64(w,32); byte(w,0x88); byte(w,I32_WRAP); get(w,SHIFT); byte(w,SHR); set(w,dest);
}

/* Offset of the next write, relative to the low end in either direction.
   DONE counts completed bytes; TAKE bytes are written in the next copy. */
static void next_offset(Writer *w) {
    get(w,BYTES); get(w,DONE); byte(w,SUB); get(w,TAKE); byte(w,SUB);
    get(w,DONE); get(w,BACK); byte(w,SELECT);
}
static void finish_part(Writer *w) {
    get(w,DONE); get(w,TAKE); byte(w,ADD); op_index(w,0x22,DONE);
    get(w,BYTES); byte(w,LT); op_index(w,BR_IF,0); byte(w,END);
}
static void propagate(Writer *w) {
    i32(w,0); set(w,DONE);
    get(w,DIST); get(w,WIDTH); byte(w,LT); begin_if(w);
    /* Each element overlaps itself. Snapshot its whole source before its
       write; those bytes may become the following element's source. */
    get(w,WIDTH); set(w,TAKE);
    byte(w,LOOP); byte(w,VOID);
    next_offset(w); set(w,COUNT); /* COUNT is restored from BYTES before retirement. */
    get(w,DST); get(w,COUNT); byte(w,ADD); get(w,SRC); get(w,COUNT); byte(w,ADD);
    get(w,TAKE); copy(w); finish_part(w);
    byte(w,ELSE);
    /* No element overlaps itself. By induction, the first DIST source
       bytes in transfer order repeat, including when DIST is not a multiple
       of WIDTH. Every full copy doubles the already-valid source window.
       Each byte is written once, in at most ceil(log2(1+BYTES/DIST)) copies. */
    byte(w,LOOP); byte(w,VOID);
    get(w,DIST); get(w,DONE); byte(w,ADD); set(w,TAKE);
    get(w,BYTES); get(w,DONE); byte(w,SUB); set(w,COUNT);
    min_local(w,TAKE,COUNT); set(w,TAKE);
    get(w,DST); next_offset(w); byte(w,ADD);
    get(w,SRC); get(w,BYTES); get(w,TAKE); byte(w,SUB); i32(w,0); get(w,BACK); byte(w,SELECT); byte(w,ADD);
    get(w,TAKE); copy(w); finish_part(w);
    byte(w,END);
}
static void copy_chunk(Writer *w) {
    /* Positive signed-in-the-direction distance can be destructive.
       Subtraction is unsigned: the other order wraps above the maximum
       admitted chunk. Physical offsets and chunks together are < 2^31. */
    get(w,SRC); get(w,DST); byte(w,SUB); get(w,DST); get(w,SRC); byte(w,SUB); get(w,BACK); byte(w,SELECT);
    op_index(w,0x22,DIST); byte(w,0x45); get(w,DIST); get(w,BYTES); byte(w,GE); byte(w,0x72); begin_if(w);
    get(w,DST); get(w,SRC); get(w,BYTES); copy(w);
    byte(w,ELSE); propagate(w); byte(w,END);
}
static void retire(Writer *w) {
    /* Once the entire chunk has succeeded, reuse the packed-span scratch
       for the one architectural stride. Both indices advance by that stride. */
    i64(w,0); get(w,BYTES); byte(w,I64_FROM_BOOL); byte(w,I64_SUB);
    get(w,BYTES); byte(w,I64_FROM_BOOL); get(w,BACK); byte(w,SELECT); set(w,S);
    op_index(w,GET,RSI); get(w,S); byte(w,I64_ADD); op_index(w,SET,RSI);
    op_index(w,GET,RDI); get(w,S); byte(w,I64_ADD); op_index(w,SET,RDI);
    op_index(w,GET,RCX); get(w,BYTES); get(w,SHIFT); byte(w,SHR); byte(w,I64_FROM_BOOL);
    byte(w,I64_SUB); op_index(w,SET,RCX);
}

void wasm_repeat_move(Writer *w, unsigned span_fn) {
    uint32_t body=begin(w);
    uleb(w,2); uleb(w,TAKE); byte(w,W_I32); uleb(w,3); byte(w,W_I64);
    op_index(w,GET,RCX); byte(w,I64_EQZ); begin_if(w); byte(w,RETURN); byte(w,END);
    get(w,MODE); i32(w,3); byte(w,AND); set(w,SHIFT);
    i32(w,1); get(w,SHIFT); byte(w,SHL); set(w,WIDTH);
    op_index(w,GET,FLAGS); byte(w,I32_WRAP); i32(w,0x400); byte(w,AND); set(w,BACK);
    op_index(w,GET,FS_BASE); i64(w,0); get(w,MODE); i32(w,REPEAT_FS); byte(w,AND); byte(w,SELECT); set(w,DELTA);
    byte(w,LOOP); byte(w,VOID);
    lookup(w,span_fn,RSI,S); lookup(w,span_fn,RDI,D);
    size_bound(w,S,COUNT); size_bound(w,D,TAKE); min_local(w,COUNT,TAKE); set(w,COUNT);
    /* Clamp by the full unsigned architectural count before narrowing. */
    op_index(w,GET,RCX); byte(w,I32_WRAP); get(w,COUNT); op_index(w,GET,RCX); get(w,COUNT);
    byte(w,I64_FROM_BOOL); byte(w,I64_LTU); byte(w,SELECT); get(w,SHIFT); byte(w,SHL); set(w,BYTES);
    first_offset(w,S,SRC); first_offset(w,D,DST); copy_chunk(w);
    retire(w);
    op_index(w,GET,RCX); byte(w,I64_EQZ); byte(w,0x45); op_index(w,BR_IF,0);
    byte(w,END); byte(w,END); close_size(w,body);
}
