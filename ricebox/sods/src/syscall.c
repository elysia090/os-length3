#include "wasm.h"

/* One synchronous kernel-less process service per translated module. The
   caller's guest registers live in that module instance, never in the host.
   A returned 0..255 terminates the process; -1 resumes the caller. */
enum { RAX = 0, RCX = 1, RDX = 2, RSI = 6, RDI = 7, R11 = 11, FLAGS = 16 };
enum { CALL_W = 0x10, TEE = 0x22, EQZ32 = 0x45, EQ32 = 0x46, NE32 = 0x47,
       AND32 = 0x71, OR32 = 0x72 };

static void low32_is(Writer *w, unsigned reg, uint32_t value) {
    op_index(w, GET, reg);
    byte(w, I32_WRAP);
    i32(w, value);
    byte(w, EQ32);
}
static void resume(Writer *w) {
    i32(w, UINT32_MAX);
    byte(w, RETURN);
}
void wasm_syscall_result(Writer *w, int64_t value) {
    const_register(w, RAX, (uint64_t)value);
    resume(w);
}

void wasm_syscall_site(Writer *w, uint64_t next, unsigned service) {
    const_register(w, RCX, next);
    op_index(w, GET, FLAGS);
    op_index(w, SET, R11);
    op_index(w, CALL_W, service);
    op_index(w, TEE, 3); /* guest block's temporary i32 */
    i32(w, UINT32_MAX);
    byte(w, NE32);
    begin_if(w);
    op_index(w, LOCAL_GET, 3);
    byte(w, RETURN);
    byte(w, END);
}

/* The narrowed values below are Linux's int syscall number/option and
   unsigned-int fd. Pointers, FS base, and write counts stay unsigned 64-bit
   through the last permission check. Service local 0 is the admitted offset. */
static void checked_offset(Writer *w, unsigned address, unsigned count_reg,
                           uint32_t fixed_size, unsigned permission) {
    op_index(w, GET, address);
    if (fixed_size) i64(w, fixed_size);
    else op_index(w, GET, count_reg);
    i32(w, permission);
    op_index(w, CALL_W, ADDRESS);
    op_index(w, TEE, 0);
    i32(w, UINT32_MAX);
    byte(w, EQ32);
    begin_if(w);
    wasm_syscall_result(w, -14); /* EFAULT before this fixed-span operation. */
    byte(w, END);
}
static void write_service(Writer *w, const Elf *e) {
    wasm_fd_output(w,e);
    op_index(w, GET, RDX);
    byte(w, I64_EQZ);
    begin_if(w);
    wasm_syscall_result(w, 0);
    byte(w, END);
    checked_offset(w, RSI, RDX, 0, 4);
    op_index(w, LOCAL_GET, 1); /* Bound stream, not the movable guest descriptor. */
    op_index(w, LOCAL_GET, 0);
    op_index(w, GET, RDX);
    byte(w, I32_WRAP);
    op_index(w, CALL_W, IO_WRITE);
    byte(w, 0xac); /* Sign-extend the actual transport result to RAX. */
    op_index(w, SET, RAX);
    resume(w);
}
/* Both arch_prctl(GET_FS) and prctl(GET_TID_ADDRESS) copy exactly one
   guest word to the second argument. A truncated destination is EFAULT. */
static void return_word(Writer *w, unsigned global) {
    checked_offset(w, RSI, 0, 8, 2);
    op_index(w, LOCAL_GET, 0);
    op_index(w, GET, global);
    wasm_scalar_mem(w, 3, 1);
    wasm_syscall_result(w, 0);
}
static void arch_prctl(Writer *w) {
    low32_is(w, RDI, 0x1002); /* ARCH_SET_FS: setting need not access mapped memory. */
    begin_if(w);
    op_index(w, GET, RSI);
    i64(w, TASK_END);
    byte(w, I64_GEU);
    begin_if(w);
    wasm_syscall_result(w, -1); /* EPERM, preserving the previous FS base. */
    byte(w, END);
    op_index(w, GET, RSI);
    op_index(w, SET, FS_BASE);
    wasm_syscall_result(w, 0);
    byte(w, END);
    low32_is(w, RDI, 0x1003); /* ARCH_GET_FS writes an unsigned long to user memory. */
    begin_if(w);
    return_word(w, FS_BASE);
    byte(w, END);
    byte(w, 0); /* Other, potentially valid arch_prctl operations are out of profile. */
}

/* One bounds-checked Wasm table dispatch per syscall, no repeated scan of
   the service list in guest execution. Holes and numbers beyond the table
   both select an explicit unsupported trap. The two aliases share bodies. */
enum Service { WRITE, EXIT, ARCH, ID, PARENT, SET_TID, PRCTL, BREAK, MMAP, SIGMASK, SIGACTION, UTS, CWD, FCNTL, DUP2, CLOSE, PIPE_IOCTL, VECTOR_WRITE, OPEN, PRINCIPAL, RESIDS, REALTIME, UNSUPPORTED };
static const struct { uint8_t nr, service; } services[] = {
    {1, WRITE}, {2, OPEN}, {3, CLOSE}, {9, MMAP}, {12, BREAK}, {13, SIGACTION}, {14, SIGMASK}, {16, PIPE_IOCTL}, {20, VECTOR_WRITE}, {33, DUP2}, {39, ID}, {60, EXIT}, {63, UTS}, {72, FCNTL}, {79, CWD},
    {102, PRINCIPAL}, {104, PRINCIPAL}, {107, PRINCIPAL}, {108, PRINCIPAL}, {110, PARENT},
    {118, RESIDS}, {120, RESIDS}, {157, PRCTL}, {158, ARCH},
    {186, ID}, {218, SET_TID}, {228, REALTIME}, {231, EXIT}
};
static void select_service(Writer *w) {
    unsigned n = sizeof(services) / sizeof(services[0]);
    for (unsigned j = 0; j <= UNSUPPORTED; ++j) { byte(w, 0x02); byte(w, 0x40); }
    op_index(w, GET, RAX);
    byte(w, I32_WRAP);
    byte(w, 0x0e); /* br_table, depth 0 is the innermost block (WRITE). */
    unsigned slots = services[n - 1].nr + 1;
    uleb(w, slots);
    for (unsigned nr = 0, j = 0; nr < slots; ++nr) {
        unsigned target = UNSUPPORTED;
        if (j < n && services[j].nr == nr) target = services[j++].service;
        uleb(w, target);
    }
    uleb(w, UNSUPPORTED);
}
/* Sample physical UTC once. No host observes the guest clock ID, destination
   or ABI. Signed division truncates toward zero; normalize a negative
   remainder so tv_nsec is always in [0, 10^9), even before the epoch. */
static void realtime(Writer *w, const Elf *e, unsigned type, unsigned table) {
    enum { SECONDS = 3, MILLIS = 5 };
    low32_is(w, RDI, 0); byte(w, EQZ32); begin_if(w); byte(w, 0); byte(w, END);
    i32(w, 0); byte(w, 0x11); uleb(w, type); uleb(w, table); /* () -> i64 */
    op_index(w, TEE, MILLIS); i64(w, 1000); byte(w, 0x7f); /* i64.div_s */
    op_index(w, LOCAL_SET, SECONDS);
    op_index(w, LOCAL_GET, MILLIS); op_index(w, LOCAL_GET, SECONDS);
    i64(w, 1000); byte(w, 0x7e); byte(w, I64_SUB); op_index(w, TEE, MILLIS);
    i64(w, 0); byte(w, 0x53); begin_if(w); /* i64.lt_s */
    op_index(w, LOCAL_GET, SECONDS); i64(w, 1); byte(w, I64_SUB); op_index(w, LOCAL_SET, SECONDS);
    op_index(w, LOCAL_GET, MILLIS); i64(w, 1000); byte(w, I64_ADD); op_index(w, LOCAL_SET, MILLIS);
    byte(w, END);
    const uint32_t off = timespec_offset(e);
    i32(w, off); op_index(w, LOCAL_GET, SECONDS); wasm_scalar_mem(w, 3, 1);
    i32(w, off + 8); op_index(w, LOCAL_GET, MILLIS); i64(w, 1000000); byte(w, 0x7e); wasm_scalar_mem(w, 3, 1);
    wasm_user_buffer(w, RSI, off, 16, 1); /* One normal store-span or an ordered prefix at a seam. */
    wasm_syscall_result(w, 0);
}
void wasm_syscall_body(Writer *w, const Elf *e, unsigned clear_tid, unsigned logical_break, unsigned signal_mask,
                       unsigned clock_type, unsigned clock_table) {
    enum { SOLE_TASK_ID = 1 };
    uint32_t body = begin(w);
    uleb(w, 6);
    uleb(w, 3); byte(w, W_I32); /* address offset, byte cursor; or arena scratch */
    uleb(w, 1); byte(w, W_I64); /* prior mask or MAP_END */
    uleb(w, 1); byte(w, W_I32); /* ARENA_PLACE */
    uleb(w, 1); byte(w, W_I64); /* proposed mask */
    uleb(w, VECTOR_I32_LOCALS); byte(w, W_I32);
    uleb(w, VECTOR_I64_LOCALS); byte(w, W_I64);
    select_service(w);
    byte(w, END); /* WRITE */
    write_service(w,e);
    byte(w, END); /* EXIT or EXIT_GROUP */
    /* The sole task never shares an mm: no user-memory clear or futex wake.
       Its own registration ceases to exist at retirement. */
    const_register(w, clear_tid, 0);
    op_index(w, GET, RDI);
    byte(w, I32_WRAP);
    i32(w, 255);
    byte(w, AND32);
    byte(w, RETURN);
    byte(w, END); /* ARCH */
    arch_prctl(w);
    byte(w, END); /* ID: getpid and gettid are equal for this sole thread-group leader. */
    wasm_syscall_result(w, SOLE_TASK_ID);
    byte(w, END); /* GETPPID: our PID namespace has exactly its init, no visible parent. */
    wasm_syscall_result(w, 0);
    byte(w, END); /* SET_TID: register the complete pointer; do not access it. */
    op_index(w, GET, RDI);
    op_index(w, SET, clear_tid);
    wasm_syscall_result(w, SOLE_TASK_ID);
    byte(w, END); /* PRCTL */
    low32_is(w, RDI, 40); /* PR_GET_TID_ADDRESS; not a general prctl implementation. */
    begin_if(w);
    return_word(w, clear_tid);
    byte(w, END);
    byte(w, 0);
    byte(w, END); /* raw brk: old address on refusal, not libc errno/-1 */
    wasm_brk(w, e, logical_break);
    resume(w);
    byte(w, END); /* profile-admitted mmap or an explicit unsupported trap */
    wasm_mmap(w, e, logical_break);
    resume(w);
    byte(w, END); /* raw kernel signal set: one guest word per task */
    wasm_sigmask(w, signal_mask);
    byte(w, END); /* per-signal disposition record; not a signal delivery */
    wasm_sigaction(w, e);
    byte(w, END); /* raw uname: a user-mode guest identity, not the host kernel */
    wasm_uts(w, e);
    byte(w, END); /* raw getcwd of the guest's root, not the host's working directory */
    op_index(w,GET,RSI); i64(w,2); byte(w,I64_LTU);
    begin_if(w); wasm_syscall_result(w,-34); byte(w,END); /* ERANGE before touching buf */
    wasm_user_short_out(w,RDI,'/'); /* little-endian '/' followed by NUL */
    wasm_syscall_result(w,2); /* byte count including NUL, not a libc pointer */
    byte(w, END); /* private guest descriptor operations */
    wasm_fcntl(w,e);
    byte(w, END);
    wasm_dup2(w,e);
    byte(w, END);
    wasm_close(w,e);
    byte(w, END); /* Only specific nonterminal control requests are admitted. */
    wasm_pipe_ioctl(w,e);
    byte(w, END);
    wasm_vector_write(w,e);
    byte(w, END); /* Open a named guest device, never a host descriptor. */
    wasm_open(w,e);
    byte(w, END); /* UID, EUID, GID and EGID all denote this guest principal. */
    wasm_syscall_result(w,GUEST_PRINCIPAL);
    byte(w, END); /* Real, effective, saved: three ordered 32-bit outputs. */
    wasm_user_resids(w);
    byte(w, END); /* Raw clock_gettime: only the private realtime port. */
    realtime(w, e, clock_type, clock_table);
    byte(w, END); /* UNSUPPORTED */
    byte(w, 0);
    byte(w, END);
    close_size(w, body);
}
