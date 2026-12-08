#include "wasm.h"

/* Linux x86-64 rt_sigprocmask(how, set, oldset, size).
   Locals belong to the root service, also called by all cold fragments. */
enum { HOW = 7, NEWSET = 6, OLDSET = 2, SIZE = 10 };
enum { PRIOR = MAP_END, PROPOSED = ARENA_PLACE + 1 };
enum { ELSE = 0x05, EQZ32 = 0x45, EQ32 = 0x46, GTU32 = 0x4b };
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
    wasm_user_word(w, NEWSET, PROPOSED, 0);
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
    wasm_user_word(w, OLDSET, PRIOR, 1); byte(w, END);
    wasm_syscall_result(w, 0);
}
