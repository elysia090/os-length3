#include "wasm.h"

/* Emit Linux user copies; normal guest *instructions* use operand checks.
   Both peers are private to this synchronous service. Words stay in i64
   locals; structures stay in the inaccessible process metadata page. */
enum { OFFSET = 0, CURSOR = 1 };
enum { TEE = 0x22, CALL_W = 0x10, ELSE = 0x05, EQZ32 = 0x45, NE32 = 0x47,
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
