#include "wasm.h"

/* Emit Linux user copies; normal guest *instructions* use operand checks.
   Both peers are private to this synchronous service. Words stay in i64
   locals; structures stay in the inaccessible process metadata page. */
enum { OFFSET = 0, CURSOR = 1 };
enum { TEE = 0x22, CALL_W = 0x10, ELSE = 0x05, EQZ32 = 0x45, EQ32 = 0x46, NE32 = 0x47,
       LTU32 = 0x49, ADD32 = 0x6a, SHL32 = 0x74, SHL64 = 0x86, SHRU64 = 0x88 };
typedef struct { unsigned peer, bytes; int word, to_guest; } Copy;

static void probe(Writer *w, unsigned pointer, unsigned bytes, int to_guest) {
    op_index(w, GET, pointer);
    if (bytes == 1) {
        op_index(w, LOCAL_GET, CURSOR); byte(w, I64_FROM_BOOL); byte(w, I64_ADD);
    }
    i64(w, bytes); i32(w, to_guest ? 2 : 4); op_index(w, CALL_W, ADDRESS);
    op_index(w, TEE, OFFSET); i32(w, UINT32_MAX); byte(w, NE32);
}
static void bit_position(Writer *w) {
    op_index(w, LOCAL_GET, CURSOR); i32(w, 3); byte(w, SHL32); byte(w, I64_FROM_BOOL);
}
static void byte_address(Writer *w, Copy c) {
    i32(w, c.peer); op_index(w, LOCAL_GET, CURSOR); byte(w, ADD32);
}
static void full_copy(Writer *w, Copy c) {
    if (!c.word) {
        if (c.to_guest) { op_index(w, LOCAL_GET, OFFSET); i32(w, c.peer); }
        else { i32(w, c.peer); op_index(w, LOCAL_GET, OFFSET); }
        i32(w, c.bytes); wasm_memory_copy(w); return;
    }
    op_index(w, LOCAL_GET, OFFSET);
    if (c.to_guest) op_index(w, LOCAL_GET, c.peer);
    wasm_scalar_mem(w, 3, c.to_guest);
    if (!c.to_guest) op_index(w, LOCAL_SET, c.peer);
}
static void byte_copy(Writer *w, Copy c) {
    if (!c.word) {
        if (c.to_guest) { op_index(w, LOCAL_GET, OFFSET); byte_address(w, c); }
        else { byte_address(w, c); op_index(w, LOCAL_GET, OFFSET); }
        wasm_scalar_mem(w, 0, 0); wasm_scalar_mem(w, 0, 1); return;
    }
    if (c.to_guest) {
        op_index(w, LOCAL_GET, OFFSET); op_index(w, LOCAL_GET, c.peer);
        bit_position(w); byte(w, SHRU64); wasm_scalar_mem(w, 0, 1);
    } else {
        op_index(w, LOCAL_GET, c.peer); op_index(w, LOCAL_GET, OFFSET);
        wasm_scalar_mem(w, 0, 0); bit_position(w); byte(w, SHL64); byte(w, I64_OR);
        op_index(w, LOCAL_SET, c.peer);
    }
}
/* One successful span check, or at most bytes single-byte checks at a seam.
   A failed input snapshot is never committed; a failed output may expose
   exactly the prefix already copied. No host pointers or callbacks. */
static void copy(Writer *w, unsigned pointer, Copy c) {
    probe(w, pointer, c.bytes, c.to_guest); begin_if(w); full_copy(w, c); byte(w, ELSE);
    i32(w, 0); op_index(w, LOCAL_SET, CURSOR);
    if (c.word && !c.to_guest) { i64(w, 0); op_index(w, LOCAL_SET, c.peer); }
    byte(w, 0x03); byte(w, 0x40);
    probe(w, pointer, 1, c.to_guest); byte(w, EQZ32); begin_if(w);
    wasm_syscall_result(w, -14); byte(w, END);
    byte_copy(w, c);
    op_index(w, LOCAL_GET, CURSOR); i32(w, 1); byte(w, ADD32); op_index(w, TEE, CURSOR);
    i32(w, c.bytes); byte(w, LTU32); op_index(w, 0x0d, 0);
    byte(w, END); byte(w, END);
}
void wasm_user_word(Writer *w, unsigned pointer, unsigned word_local, int to_guest) {
    copy(w, pointer, (Copy){word_local, 8, 1, to_guest});
}
void wasm_user_buffer(Writer *w, unsigned pointer, uint32_t private_offset, unsigned n, int to_guest) {
    copy(w, pointer, (Copy){private_offset, n, 0, to_guest});
}

/* Copy a larger immutable record with the existing ADDRESS function. The
   normal case is one probe and one bulk copy. For a fixed address the
   admitted positive lengths form a prefix: on a seam, keep the known-good
   physical offset and find the longest permitted length by binary search.
   No second copy of the region tree in every ELF with a syscall. */
static void record_out(Writer *w, unsigned pointer, uint32_t source, unsigned bytes, int dynamic, int file) {
    enum { HIGH = 2, DEST_VA = 3, TAKE = 4, MID = 5 };
    i32(w,0); op_index(w,LOCAL_SET,CURSOR);
    if(file) { byte(w,0x02);byte(w,0x40); }
    byte(w,0x03); byte(w,0x40);
    op_index(w,GET,pointer); op_index(w,LOCAL_GET,CURSOR); byte(w,I64_FROM_BOOL); byte(w,I64_ADD);
    op_index(w,TEE,DEST_VA);
    if(file) op_index(w,LOCAL_GET,bytes); else i32(w,bytes); op_index(w,LOCAL_GET,CURSOR); byte(w,0x6b); op_index(w,TEE,HIGH);
    op_index(w,TEE,TAKE); byte(w,I64_FROM_BOOL); i32(w,2); op_index(w,CALL_W,ADDRESS);
    op_index(w,TEE,OFFSET); i32(w,UINT32_MAX); byte(w,0x46); begin_if(w);
    op_index(w,LOCAL_GET,DEST_VA); i64(w,1); i32(w,2); op_index(w,CALL_W,ADDRESS);
    op_index(w,TEE,OFFSET); i32(w,UINT32_MAX); byte(w,0x46); begin_if(w);
    if(file) op_index(w,0x0c,3); else wasm_syscall_result(w,-14); byte(w,END);
    i32(w,1); op_index(w,LOCAL_SET,TAKE); /* TAKE works, HIGH does not. */
    byte(w,0x02); byte(w,0x40); byte(w,0x03); byte(w,0x40);
    op_index(w,LOCAL_GET,HIGH); op_index(w,LOCAL_GET,TAKE); byte(w,0x6b);
    i32(w,1); byte(w,0x4d); op_index(w,0x0d,1); /* high-low <= 1 */
    op_index(w,LOCAL_GET,DEST_VA); op_index(w,LOCAL_GET,HIGH); op_index(w,LOCAL_GET,TAKE);
    byte(w,ADD32); i32(w,1); byte(w,0x76); byte(w,I64_FROM_BOOL); op_index(w,TEE,MID);
    i32(w,2); op_index(w,CALL_W,ADDRESS); i32(w,UINT32_MAX); byte(w,0x46); begin_if(w);
    op_index(w,LOCAL_GET,MID); byte(w,I32_WRAP); op_index(w,LOCAL_SET,HIGH);
    byte(w,ELSE); op_index(w,LOCAL_GET,MID); byte(w,I32_WRAP); op_index(w,LOCAL_SET,TAKE);
    byte(w,END); op_index(w,0x0c,0); byte(w,END); byte(w,END); byte(w,END);
    op_index(w,LOCAL_GET,OFFSET); if(dynamic) op_index(w,LOCAL_GET,source); else i32(w,source); op_index(w,LOCAL_GET,CURSOR); byte(w,ADD32);
    op_index(w,LOCAL_GET,TAKE); wasm_memory_copy(w);
    op_index(w,LOCAL_GET,CURSOR); op_index(w,LOCAL_GET,TAKE); byte(w,ADD32); op_index(w,TEE,CURSOR);
    if(file) op_index(w,LOCAL_GET,bytes); else i32(w,bytes); byte(w,LTU32); op_index(w,0x0d,0); byte(w,END);
    if(file) byte(w,END);
}

/* A fixed little-endian two-byte output, usually a single checked store.
   At a seam, write at most two independently admitted bytes in order. */
void wasm_user_record_out(Writer *w,unsigned pointer,uint32_t offset,unsigned n) {
    record_out(w,pointer,offset,n,0,0);
}
void wasm_user_dynamic_record(Writer *w,unsigned pointer,unsigned offset_local,unsigned n) {
    record_out(w,pointer,offset_local,n,1,0);
}
void wasm_file_copy(Writer *w,unsigned pointer,unsigned source,unsigned count) {
    record_out(w,pointer,source,count,1,1); /* local 1 is exact prefix copied */
}
void wasm_user_short_out(Writer *w, unsigned pointer, uint16_t value) {
    probe(w,pointer,2,1); begin_if(w);
    op_index(w,LOCAL_GET,OFFSET); i64(w,value); wasm_scalar_mem(w,1,1);
    byte(w,ELSE);
    for (unsigned i=0; i<2; ++i) {
        i32(w,i); op_index(w,LOCAL_SET,CURSOR);
        probe(w,pointer,1,1); byte(w,EQZ32); begin_if(w);
        wasm_syscall_result(w,-14); byte(w,END);
        op_index(w,LOCAL_GET,OFFSET); i64(w,(value >> (8*i)) & 255); wasm_scalar_mem(w,0,1);
    }
    byte(w,END);
}

/* x86-64 getresuid/getresgid use three ordered put_user(u32) operations.
   In the private, synchronous machine each whole word is committed or not;
   unlike copy_to_user(byte sequence), a fault cannot expose part of a word.
   A normal word needs one mapping probe; a seam needs at most four more. */
void wasm_user_resids(Writer *w) {
    enum { PTR=3, STEP=6 };
    const unsigned byte_offset[]={0,1,2,4}; /* i32 slots; PTR is an i64 */
    op_index(w,GET,7); op_index(w,LOCAL_SET,PTR);
    i32(w,0); op_index(w,LOCAL_SET,STEP);
    byte(w,0x03); byte(w,0x40); /* one loop body for the three destinations */
    op_index(w,LOCAL_GET,PTR); i64(w,4); i32(w,2); op_index(w,CALL_W,ADDRESS);
    op_index(w,TEE,OFFSET); i32(w,UINT32_MAX); byte(w,NE32); begin_if(w);
    op_index(w,LOCAL_GET,OFFSET); i64(w,GUEST_PRINCIPAL); wasm_scalar_mem(w,2,1);
    byte(w,ELSE);
    for (unsigned i=0;i<4;++i) {
        op_index(w,LOCAL_GET,PTR);
        if (i) { i64(w,i); byte(w,I64_ADD); }
        i64(w,1); i32(w,2); op_index(w,CALL_W,ADDRESS);
        op_index(w,TEE,byte_offset[i]); i32(w,UINT32_MAX); byte(w,EQ32); begin_if(w);
        wasm_syscall_result(w,-14); byte(w,END);
    }
    for (unsigned i=0;i<4;++i) {
        op_index(w,LOCAL_GET,byte_offset[i]); i64(w,(GUEST_PRINCIPAL >> (8*i)) & 255);
        wasm_scalar_mem(w,0,1);
    }
    byte(w,END);
    op_index(w,LOCAL_GET,STEP); i32(w,1); byte(w,ADD32); op_index(w,TEE,STEP);
    i32(w,3); byte(w,LTU32); begin_if(w);
    op_index(w,GET,6); op_index(w,GET,2); op_index(w,LOCAL_GET,STEP); i32(w,1); byte(w,EQ32);
    byte(w,0x1b); op_index(w,LOCAL_SET,PTR); op_index(w,0x0c,1);
    byte(w,END); byte(w,END); wasm_syscall_result(w,0);
}
