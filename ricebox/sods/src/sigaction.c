#include "wasm.h"

/* LP64 Linux kernel sigaction, not libc's larger userspace wrapper. */
enum { SIG = 7, ACT = 6, OLD = 2, SIZE = 10, ROW = ARENA_TEMP };
enum { EQZ32 = 0x45, EQ32 = 0x46, GEU32 = 0x4f, ADD32 = 0x6a,
       SUB32 = 0x6b, OR32 = 0x72, SHL32 = 0x74 };

static void present(Writer *w, unsigned reg) {
    op_index(w, GET, reg); byte(w, I64_EQZ); byte(w, EQZ32); begin_if(w);
}
static void signo(Writer *w) { op_index(w, GET, SIG); byte(w, I32_WRAP); }
static void clear_bits(Writer *w, uint32_t at, uint64_t allowed) {
    i32(w, at); i32(w, at); wasm_scalar_mem(w, 3, 0);
    i64(w, allowed); byte(w, I64_AND); wasm_scalar_mem(w, 3, 1);
}

void wasm_sigaction(Writer *w, const Elf *e) {
    const uint32_t table = actions_offset(e), proposed = table + SIGNAL_COUNT * ACTION_BYTES;
    const uint32_t prior = proposed + ACTION_BYTES;
    op_index(w, GET, SIZE); i64(w, 8); byte(w, 0x52); /* i64.ne */
    begin_if(w); wasm_syscall_result(w, -22); byte(w, END);
    present(w, ACT);
    wasm_user_buffer(w, ACT, proposed, ACTION_BYTES, 0); byte(w, END);
    signo(w); i32(w, 1); byte(w, SUB32); i32(w, SIGNAL_COUNT); byte(w, GEU32);
    begin_if(w); wasm_syscall_result(w, -22); byte(w, END);
    present(w, ACT); /* KILL and STOP are legal queries but never legal installations. */
    signo(w); i32(w, 9); byte(w, EQ32); signo(w); i32(w, 19); byte(w, EQ32); byte(w, OR32);
    begin_if(w); wasm_syscall_result(w, -22); byte(w, END); byte(w, END);
    signo(w); i32(w, 1); byte(w, SUB32); i32(w, 5); byte(w, SHL32);
    i32(w, table); byte(w, ADD32); op_index(w, LOCAL_SET, ROW);
    present(w, OLD); /* Snapshot before replacement, independent of any user-pointer alias. */
    i32(w, prior); op_index(w, LOCAL_GET, ROW); i32(w, ACTION_BYTES); wasm_memory_copy(w);
    byte(w, END);
    present(w, ACT);
    clear_bits(w, proposed + 8, UINT64_C(0xdc000807)); /* x86 UAPI_SA_FLAGS */
    clear_bits(w, proposed + 24, ~UINT64_C(0x40100)); /* unblockable KILL, STOP */
    op_index(w, LOCAL_GET, ROW); i32(w, proposed); i32(w, ACTION_BYTES); wasm_memory_copy(w);
    byte(w, END);
    present(w, OLD);
    wasm_user_buffer(w, OLD, prior, ACTION_BYTES, 1); byte(w, END);
    wasm_syscall_result(w, 0);
}
