#include "wasm.h"

/* Linux x86-64 rt_sigprocmask(how, set, oldset, size).
   Locals belong to the root service, also called by all cold fragments. */
enum { HOW = 7, NEWSET = 6, OLDSET = 2, SIZE = 10 };
enum { OFFSET = 0, CURSOR = 1, PRIOR = MAP_END, PROPOSED = ARENA_PLACE + 1 };
enum { CALL_W = 0x10, TEE = 0x22, ELSE = 0x05, EQZ32 = 0x45, EQ32 = 0x46,
       NE32 = 0x47, LTU32 = 0x49, GTU32 = 0x4b, ADD32 = 0x6a, SHL32 = 0x74,
       SHL64 = 0x86, SHRU64 = 0x88 };

/* Put one authorized physical offset in OFFSET, leave success on the stack. */
static void probe(Writer *w, unsigned pointer, unsigned bytes, int storing) {
    op_index(w, GET, pointer);
    if (bytes == 1) {
        op_index(w, LOCAL_GET, CURSOR); byte(w, I64_FROM_BOOL); byte(w, I64_ADD);
    }
    i64(w, bytes); i32(w, storing ? 2 : 4); op_index(w, CALL_W, ADDRESS);
    op_index(w, TEE, OFFSET); i32(w, UINT32_MAX); byte(w, NE32);
}
static void bit_position(Writer *w) {
    op_index(w, LOCAL_GET, CURSOR); i32(w, 3); byte(w, SHL32); byte(w, I64_FROM_BOOL);
}

/* Kernel user copies, unlike x86 scalar stores, can expose a written prefix.
   Normal path: one span lookup and one word access. Only a failed word lookup
   enters the loop, bounded by eight iterations even for adjacent mappings. */
static void copy_word(Writer *w, unsigned pointer, unsigned word, int storing) {
    probe(w, pointer, 8, storing); begin_if(w);
    op_index(w, LOCAL_GET, OFFSET);
    if (storing) op_index(w, LOCAL_GET, word);
    wasm_scalar_mem(w, 3, storing);
    if (!storing) op_index(w, LOCAL_SET, word);
    byte(w, ELSE);
    i32(w, 0); op_index(w, LOCAL_SET, CURSOR);
    if (!storing) { i64(w, 0); op_index(w, LOCAL_SET, word); }
    byte(w, 0x03); byte(w, 0x40); /* loop, 0 <= cursor < 8 */
    probe(w, pointer, 1, storing); byte(w, EQZ32); begin_if(w);
    wasm_syscall_result(w, -14); byte(w, END);
    if (storing) {
        op_index(w, LOCAL_GET, OFFSET); op_index(w, LOCAL_GET, word);
        bit_position(w); byte(w, SHRU64); wasm_scalar_mem(w, 0, 1);
    } else {
        op_index(w, LOCAL_GET, word); op_index(w, LOCAL_GET, OFFSET);
        wasm_scalar_mem(w, 0, 0); bit_position(w); byte(w, SHL64); byte(w, I64_OR);
        op_index(w, LOCAL_SET, word);
    }
    op_index(w, LOCAL_GET, CURSOR); i32(w, 1); byte(w, ADD32); op_index(w, TEE, CURSOR);
    i32(w, 8); byte(w, LTU32); op_index(w, 0x0d, 0);
    byte(w, END); byte(w, END);
}
static void how_equals(Writer *w, unsigned mode) {
    op_index(w, GET, HOW); byte(w, I32_WRAP); i32(w, mode); byte(w, EQ32);
}
static void if_present(Writer *w, unsigned pointer) {
    op_index(w, GET, pointer); byte(w, I64_EQZ); byte(w, EQZ32); begin_if(w);
}

void wasm_sigmask(Writer *w, unsigned mask) {
    op_index(w, GET, SIZE); i64(w, 8); byte(w, 0x52); /* i64.ne */
    begin_if(w); wasm_syscall_result(w, -22); byte(w, END);
    op_index(w, GET, mask); op_index(w, LOCAL_SET, PRIOR);
    if_present(w, NEWSET);
    copy_word(w, NEWSET, PROPOSED, 0);
    op_index(w, GET, HOW); byte(w, I32_WRAP); i32(w, 2); byte(w, GTU32);
    begin_if(w); wasm_syscall_result(w, -22); byte(w, END);
    how_equals(w, 0); byte(w, 0x04); byte(w, W_I64); /* BLOCK */
    op_index(w, LOCAL_GET, PRIOR); op_index(w, LOCAL_GET, PROPOSED); byte(w, I64_OR);
    byte(w, ELSE); how_equals(w, 1); byte(w, 0x04); byte(w, W_I64); /* UNBLOCK */
    op_index(w, LOCAL_GET, PRIOR); op_index(w, LOCAL_GET, PROPOSED); i64(w, UINT64_MAX);
    byte(w, I64_XOR); byte(w, I64_AND);
    byte(w, ELSE); op_index(w, LOCAL_GET, PROPOSED); /* SETMASK */
    byte(w, END); byte(w, END);
    i64(w, ~UINT64_C(0x40100)); byte(w, I64_AND); /* neither SIGKILL nor SIGSTOP */
    op_index(w, SET, mask); byte(w, END);
    if_present(w, OLDSET);
    copy_word(w, OLDSET, PRIOR, 1); byte(w, END);
    wasm_syscall_result(w, 0);
}
