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
static void result(Writer *w, int64_t value) {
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
    result(w, -14); /* EFAULT; no memory or process state was modified. */
    byte(w, END);
}
static void write_service(Writer *w) {
    low32_is(w, RDI, 1);
    low32_is(w, RDI, 2);
    byte(w, OR32);
    byte(w, EQZ32);
    begin_if(w);
    result(w, -9); /* EBADF */
    byte(w, END);
    op_index(w, GET, RDX);
    byte(w, I64_EQZ);
    begin_if(w);
    result(w, 0);
    byte(w, END);
    checked_offset(w, RSI, RDX, 0, 4);
    op_index(w, GET, RDI);
    byte(w, I32_WRAP);
    op_index(w, LOCAL_GET, 0);
    op_index(w, GET, RDX);
    byte(w, I32_WRAP);
    op_index(w, CALL_W, IO_WRITE);
    byte(w, 0xac); /* Sign-extend the actual transport result to RAX. */
    op_index(w, SET, RAX);
    resume(w);
}
static void arch_prctl(Writer *w) {
    low32_is(w, RDI, 0x1002); /* ARCH_SET_FS: setting need not access mapped memory. */
    begin_if(w);
    op_index(w, GET, RSI);
    i64(w, TASK_END);
    byte(w, I64_GEU);
    begin_if(w);
    result(w, -1); /* EPERM, preserving the previous FS base. */
    byte(w, END);
    op_index(w, GET, RSI);
    op_index(w, SET, FS_BASE);
    result(w, 0);
    byte(w, END);
    low32_is(w, RDI, 0x1003); /* ARCH_GET_FS writes an unsigned long to user memory. */
    begin_if(w);
    checked_offset(w, RSI, 0, 8, 2);
    op_index(w, LOCAL_GET, 0);
    op_index(w, GET, FS_BASE);
    wasm_scalar_mem(w, 3, 1);
    result(w, 0);
    byte(w, END);
    byte(w, 0); /* Other, potentially valid arch_prctl operations are out of profile. */
}

void wasm_syscall_body(Writer *w) {
    uint32_t body = begin(w);
    uleb(w, 1); uleb(w, 1); byte(w, W_I32);
    low32_is(w, RAX, 60);
    low32_is(w, RAX, 231);
    byte(w, OR32);
    begin_if(w);
    op_index(w, GET, RDI);
    byte(w, I32_WRAP);
    i32(w, 255);
    byte(w, AND32);
    byte(w, RETURN);
    byte(w, END);
    low32_is(w, RAX, 1);
    begin_if(w);
    write_service(w);
    byte(w, END);
    low32_is(w, RAX, 158);
    begin_if(w);
    arch_prctl(w);
    byte(w, END);
    byte(w, 0); /* Unimplemented process service is never a fabricated success. */
    byte(w, END);
    close_size(w, body);
}
