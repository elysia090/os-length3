#include "wasm.h"

/* Snapshot guest headers before exposing bytes. Drain a private stream in
   complete page-sized pieces. A target is never allowed to turn a fault in
   the middle of a piece into an already-accepted prefix of that piece. */
enum { OFFSET=0, CHANNEL=1, COUNT=2, BASE=3, RECORD=4, LENGTH=5,
       ARRAY=6, END_RECORD, TOTAL, BAD_RANGE, DONE, CHUNK, FILLED, LEFT,
       TAKE, HIGH, MID, NEED, SEND_FROM, SINK, REMAIN, DATA, VA };
_Static_assert(DATA == 6 + VECTOR_I32_LOCALS && VA == DATA + VECTOR_I64_LOCALS - 1,
               "Wasm local declarations must match the vector cursor");
enum { MAX_TRANSFER=0x7ffff000 };
enum { CALL_W=0x10, TEE=0x22, ELSE=0x05, BLOCK=0x02, LOOP=0x03, BR=0x0c, BR_IF=0x0d,
       EMPTY=0x40, SELECT=0x1b, ZERO=0x45, EQ=0x46, NE=0x47, LTU=0x49, GTS=0x4a,
       GTU=0x4b, LEU=0x4d, ADD=0x6a, SUB=0x6b, SHL=0x74, SHRU=0x76 };
static void get(Writer *w,unsigned i) { op_index(w,LOCAL_GET,i); }
static void set(Writer *w,unsigned i) { op_index(w,LOCAL_SET,i); }
static void tee(Writer *w,unsigned i) { op_index(w,TEE,i); }
static void put(Writer *w,unsigned i,uint32_t x) { i32(w,x); set(w,i); }
static void plus(Writer *w,unsigned i,unsigned n) { get(w,i); get(w,n); byte(w,ADD); set(w,i); }
static void minus(Writer *w,unsigned i,unsigned n) { get(w,i); get(w,n); byte(w,SUB); set(w,i); }
static void next_record(Writer *w) { get(w,RECORD); i32(w,16); byte(w,ADD); set(w,RECORD); }
static void mem(Writer *w,unsigned op,unsigned align,unsigned displacement) {
    byte(w,op); uleb(w,align); uleb(w,displacement);
}
static void finish(Writer *w) {
    byte(w,0xac); op_index(w,SET,0); i32(w,UINT32_MAX); byte(w,RETURN);
}
static void reject_if(Writer *w,int errno_) {
    begin_if(w); wasm_syscall_result(w,errno_); byte(w,END);
}
static void copy_fault(Writer *w) {
    get(w,DONE); i32(w,-14); get(w,DONE); byte(w,SELECT); finish(w);
}
static void read_offset(Writer *w,unsigned length) {
    get(w,VA); get(w,length); byte(w,I64_FROM_BOOL); i32(w,4); op_index(w,CALL_W,ADDRESS);
}
static void bounded_min(Writer *w,unsigned a,unsigned b) {
    get(w,a); get(w,b); get(w,a); get(w,b); byte(w,LTU); byte(w,SELECT);
}

/* VA/NEED -> OFFSET/TAKE. The usual case is exactly one full-range check.
   Only on a mapping seam, find the longest readable prefix (lengths are
   monotone at one fixed address). A following unmapped byte publishes nothing. */
static void read_piece(Writer *w) {
    get(w,NEED); set(w,TAKE);
    read_offset(w,TAKE); tee(w,OFFSET); i32(w,UINT32_MAX); byte(w,EQ); begin_if(w);
    put(w,TAKE,1); read_offset(w,TAKE); tee(w,OFFSET); i32(w,UINT32_MAX); byte(w,EQ);
    begin_if(w); copy_fault(w); byte(w,END);
    get(w,NEED); set(w,HIGH);
    byte(w,BLOCK); byte(w,EMPTY); byte(w,LOOP); byte(w,EMPTY);
    get(w,HIGH); get(w,TAKE); byte(w,SUB); i32(w,1); byte(w,LEU); op_index(w,BR_IF,1);
    get(w,HIGH); get(w,TAKE); byte(w,ADD); i32(w,1); byte(w,SHRU); set(w,MID);
    read_offset(w,MID); i32(w,UINT32_MAX); byte(w,EQ); begin_if(w);
    get(w,MID); set(w,HIGH); byte(w,ELSE); get(w,MID); set(w,TAKE); byte(w,END);
    op_index(w,BR,0); byte(w,END); byte(w,END); byte(w,END);
}

/* Headers normally occupy one checked contiguous mapping. At a seam
   assemble only this record, preserving the order of individual faults. */
static void record_source(Writer *w,unsigned table) {
    get(w,ARRAY); i32(w,UINT32_MAX); byte(w,EQ); begin_if(w);
    op_index(w,GET,6); get(w,RECORD); i32(w,table); byte(w,SUB);
    byte(w,I64_FROM_BOOL); byte(w,I64_ADD); set(w,VA);
    get(w,RECORD); set(w,SINK); put(w,NEED,16);
    byte(w,LOOP); byte(w,EMPTY); read_piece(w);
    get(w,SINK); get(w,OFFSET); get(w,TAKE); wasm_memory_copy(w);
    get(w,VA); get(w,TAKE); byte(w,I64_FROM_BOOL); byte(w,I64_ADD); set(w,VA);
    plus(w,SINK,TAKE); minus(w,NEED,TAKE); get(w,NEED); op_index(w,BR_IF,0); byte(w,END);
    get(w,RECORD); set(w,OFFSET); byte(w,ELSE);
    get(w,ARRAY); get(w,RECORD); i32(w,table); byte(w,SUB); byte(w,ADD); set(w,OFFSET);
    byte(w,END);
}
static void import_headers(Writer *w,unsigned table) {
    op_index(w,GET,2); byte(w,I32_WRAP); tee(w,COUNT); i32(w,IOV_LIMIT); byte(w,GTU); reject_if(w,-22);
    get(w,COUNT); byte(w,ZERO); begin_if(w); wasm_syscall_result(w,0); byte(w,END);
    get(w,COUNT); i32(w,4); byte(w,SHL); tee(w,NEED); i32(w,table); byte(w,ADD); set(w,END_RECORD);
    /* Don't let a wrapped header pointer reenter a low guest mapping. */
    op_index(w,GET,6); i64(w,TASK_END); get(w,NEED); byte(w,I64_FROM_BOOL); byte(w,I64_SUB);
    byte(w,0x56); reject_if(w,-14); /* i64.gt_u */
    op_index(w,GET,6); get(w,NEED); byte(w,I64_FROM_BOOL); i32(w,4);
    op_index(w,CALL_W,ADDRESS); set(w,ARRAY); put(w,RECORD,table);
    byte(w,LOOP); byte(w,EMPTY); record_source(w,table);
    get(w,OFFSET); mem(w,0x29,3,0); set(w,BASE);
    get(w,OFFSET); mem(w,0x29,3,8); tee(w,LENGTH); i64(w,0); byte(w,0x53); reject_if(w,-22);
    /* Signed-length/header failures win over range errors in earlier records.
       Linux's one-element import applies MAX_RW_COUNT before access_ok. */
    i32(w,MAX_TRANSFER); get(w,TOTAL); byte(w,SUB); set(w,REMAIN);
    get(w,LENGTH); byte(w,I32_WRAP); get(w,REMAIN);
    get(w,LENGTH); get(w,REMAIN); byte(w,I64_FROM_BOOL); byte(w,I64_LTU); byte(w,SELECT); set(w,TAKE);
    get(w,BAD_RANGE);
    get(w,BASE); i64(w,TASK_END); byte(w,0x56); byte(w,0x72);
    get(w,TAKE); byte(w,I64_FROM_BOOL); get(w,LENGTH); get(w,COUNT); i32(w,1); byte(w,EQ); byte(w,SELECT);
    i64(w,TASK_END); get(w,BASE); byte(w,I64_SUB); byte(w,0x56); byte(w,0x72); set(w,BAD_RANGE);
    get(w,RECORD); get(w,BASE); mem(w,0x37,3,0);
    get(w,RECORD); get(w,TAKE); mem(w,0x36,2,8);
    plus(w,TOTAL,TAKE); next_record(w); get(w,RECORD); get(w,END_RECORD); byte(w,LTU);
    op_index(w,BR_IF,0); byte(w,END); get(w,BAD_RANGE); reject_if(w,-14);
    get(w,TOTAL); byte(w,ZERO); begin_if(w); wasm_syscall_result(w,0); byte(w,END);
}

void wasm_vector_write(Writer *w,const Elf *e) {
    const unsigned table=iov_offset(e), scratch=pipe_offset(e);
    wasm_fd_output(w,e); import_headers(w,table); put(w,RECORD,table);
    byte(w,LOOP); byte(w,EMPTY); /* one synchronous offer per complete chunk */
    get(w,TOTAL); get(w,DONE); byte(w,SUB); set(w,REMAIN); put(w,CHUNK,PIPE_CHUNK);
    bounded_min(w,REMAIN,CHUNK); set(w,CHUNK); put(w,FILLED,0); put(w,SEND_FROM,scratch);
    byte(w,LOOP); byte(w,EMPTY);
    byte(w,BLOCK); byte(w,EMPTY); byte(w,LOOP); byte(w,EMPTY);
    get(w,LEFT); op_index(w,BR_IF,1);
    get(w,RECORD); mem(w,0x29,3,0); set(w,DATA);
    get(w,RECORD); mem(w,0x28,2,8); set(w,LEFT); next_record(w);
    op_index(w,BR,0); byte(w,END); byte(w,END); /* positive TOTAL guarantees a nonempty row */
    get(w,CHUNK); get(w,FILLED); byte(w,SUB); set(w,REMAIN);
    bounded_min(w,LEFT,REMAIN); set(w,NEED); get(w,DATA); set(w,VA); read_piece(w);
    get(w,TAKE); get(w,CHUNK); byte(w,EQ); begin_if(w);
    get(w,OFFSET); set(w,SEND_FROM); /* one contiguous offer needs no staging copy */
    byte(w,ELSE); i32(w,scratch); get(w,FILLED); byte(w,ADD);
    get(w,OFFSET); get(w,TAKE); wasm_memory_copy(w); byte(w,END);
    get(w,DATA); get(w,TAKE); byte(w,I64_FROM_BOOL); byte(w,I64_ADD); set(w,DATA);
    minus(w,LEFT,TAKE); plus(w,FILLED,TAKE); get(w,FILLED); get(w,CHUNK); byte(w,LTU);
    op_index(w,BR_IF,0); byte(w,END);
    get(w,CHANNEL); get(w,SEND_FROM); get(w,CHUNK); op_index(w,CALL_W,IO_WRITE); tee(w,TAKE);
    i32(w,0); byte(w,0x48); begin_if(w);
    get(w,DONE); get(w,TAKE); get(w,DONE); byte(w,SELECT); finish(w); byte(w,END);
    get(w,TAKE); get(w,CHUNK); byte(w,GTU); begin_if(w); byte(w,0); byte(w,END); /* invalid transport */
    plus(w,DONE,TAKE); get(w,TAKE); get(w,CHUNK); byte(w,NE);
    begin_if(w); get(w,DONE); finish(w); byte(w,END);
    get(w,DONE); get(w,TOTAL); byte(w,LTU); op_index(w,BR_IF,0); byte(w,END);
    get(w,DONE); finish(w);
}
