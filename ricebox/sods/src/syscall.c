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
enum Service { READ, SEEK, WRITE, EXIT, ARCH, ID, GROUP_FOR_PID, PARENT, SET_TID, PRCTL, BREAK, MMAP, UNMAP, SIGMASK, SIGACTION, UTS, CWD, FCNTL, DUP2, CLOSE, PIPE_IOCTL, VECTOR_WRITE, PATH_OP, PRINCIPAL, RESIDS, REALTIME, LIMIT, UNSUPPORTED };
/* Zero is a hole, so no sort or parallel numbering invariant is required. */
static const uint8_t service_for_nr[] = {
    [0]=READ+1, [8]=SEEK+1, [1]=WRITE+1, [2]=PATH_OP+1, [4]=PATH_OP+1, [3]=CLOSE+1, [9]=MMAP+1, [11]=UNMAP+1,
    [12]=BREAK+1, [13]=SIGACTION+1, [14]=SIGMASK+1, [16]=PIPE_IOCTL+1,
    [20]=VECTOR_WRITE+1, [33]=DUP2+1, [302]=LIMIT+1, [39]=ID+1, [111]=ID+1, [121]=GROUP_FOR_PID+1, [124]=GROUP_FOR_PID+1, [60]=EXIT+1, [63]=UTS+1,
    [72]=FCNTL+1, [79]=CWD+1, [102]=PRINCIPAL+1, [104]=PRINCIPAL+1,
    [107]=PRINCIPAL+1, [108]=PRINCIPAL+1, [110]=PARENT+1, [118]=RESIDS+1,
    [120]=RESIDS+1, [157]=PRCTL+1, [158]=ARCH+1, [186]=ID+1,
    [439]=PATH_OP+1, [218]=SET_TID+1, [228]=REALTIME+1, [231]=EXIT+1,
};
_Static_assert(UNSUPPORTED < 255, "service IDs fit the syscall map");

static void select_service(Writer *w) {
    for (unsigned j = 0; j <= UNSUPPORTED; ++j) { byte(w, 0x02); byte(w, 0x40); }
    op_index(w, GET, RAX);
    byte(w, I32_WRAP);
    byte(w, 0x0e); /* One runtime br_table; depths are enum Service values. */
    uleb(w, sizeof(service_for_nr));
    for (unsigned nr = 0; nr < sizeof(service_for_nr); ++nr)
        uleb(w, service_for_nr[nr] ? service_for_nr[nr]-1 : UNSUPPORTED);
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
/* Read the finite limits actually installed by this one-task, 64-fd profile.
   Resource setters and unrelated limits are not approximated. The private
   16-byte copyout scratch is never retained past the synchronous service. */
static void resource_limits(Writer *w,const Elf *e) {
    op_index(w,GET,RDX); byte(w,I64_EQZ); byte(w,EQZ32);
    begin_if(w);byte(w,0);byte(w,END);
    op_index(w,GET,RDI);byte(w,I32_WRAP);i32(w,1);byte(w,0x4b);
    begin_if(w);wasm_syscall_result(w,-3);byte(w,END);
    op_index(w,GET,RSI);byte(w,I32_WRAP);i32(w,16);byte(w,0x4f);
    begin_if(w);wasm_syscall_result(w,-22);byte(w,END);
    low32_is(w,RSI,6);byte(w,0x04);byte(w,W_I64);i64(w,1); /* RLIMIT_NPROC */
    byte(w,0x05);low32_is(w,RSI,7);byte(w,EQZ32);begin_if(w);byte(w,0);byte(w,END);
    i64(w,FD_COUNT);byte(w,END);op_index(w,LOCAL_SET,3); /* RLIMIT_NOFILE */
    op_index(w,GET,10);byte(w,I64_EQZ);begin_if(w);wasm_syscall_result(w,0);byte(w,END);
    uint32_t area=timespec_offset(e);
    for(unsigned i=0;i<2;++i){i32(w,area+i*8);op_index(w,LOCAL_GET,3);wasm_scalar_mem(w,3,1);}
    wasm_user_buffer(w,10,area,16,1);wasm_syscall_result(w,0);
}
typedef struct {
    const Elf *elf;
    unsigned clear_tid, heap, signal_mask, clock_type, clock_table;
} Services;

/* The case labels, not body position or comments, bind implementation to
   number. Omitting an enum case is a compile error under the normal flags. */
static void emit_service(Writer *w, enum Service kind, Services s) {
    enum { SOLE_TASK_ID = 1 };
    switch (kind) {
    case READ: wasm_file_read(w,s.elf); break;
    case SEEK: wasm_file_seek(w,s.elf); break;
    case WRITE: write_service(w, s.elf); break;
    case EXIT:
        /* A sole task never shares its mm: retire the registration only. */
        const_register(w, s.clear_tid, 0);
        op_index(w, GET, RDI); byte(w, I32_WRAP); i32(w, 255); byte(w, AND32); byte(w, RETURN);
        break;
    case ARCH: arch_prctl(w); break;
    case ID: wasm_syscall_result(w, SOLE_TASK_ID); break;
    case GROUP_FOR_PID:
        /* Isolated, noninteractive session: the sole task is its own leader.
           Linux narrows the selector to pid_t. Zero means the caller. */
        op_index(w,GET,RDI);byte(w,I32_WRAP);i32(w,SOLE_TASK_ID);byte(w,0x4d);
        byte(w,0x04);byte(w,W_I64);i64(w,SOLE_TASK_ID);byte(w,0x05);i64(w,(uint64_t)-3);
        byte(w,END);op_index(w,SET,RAX);resume(w);break;
    case PARENT: wasm_syscall_result(w, 0); break;
    case SET_TID:
        op_index(w, GET, RDI); op_index(w, SET, s.clear_tid);
        wasm_syscall_result(w, SOLE_TASK_ID); break;
    case PRCTL:
        low32_is(w, RDI, 40); /* PR_GET_TID_ADDRESS */
        begin_if(w); return_word(w, s.clear_tid); byte(w, END);
        byte(w, 0); break;
    case BREAK: wasm_brk(w, s.elf, s.heap); resume(w); break;
    case UNMAP: wasm_munmap(w,s.elf,s.heap); break;
    case MMAP: wasm_mmap(w, s.elf, s.heap); resume(w); break;
    case SIGMASK: wasm_sigmask(w, s.signal_mask); break;
    case SIGACTION: wasm_sigaction(w, s.elf); break;
    case UTS: wasm_uts(w, s.elf); break;
    case CWD:
        op_index(w, GET, RSI); i64(w, 2); byte(w, I64_LTU);
        begin_if(w); wasm_syscall_result(w, -34); byte(w, END); /* ERANGE before touching buf */
        wasm_user_short_out(w, RDI, '/'); wasm_syscall_result(w, 2); break;
    case FCNTL: wasm_fcntl(w, s.elf); break;
    case DUP2: wasm_dup2(w, s.elf); break;
    case CLOSE: wasm_close(w, s.elf); break;
    case PIPE_IOCTL: wasm_pipe_ioctl(w, s.elf); break;
    case VECTOR_WRITE: wasm_vector_write(w, s.elf); break;
    case PATH_OP: wasm_path_service(w, s.elf); break;
    case PRINCIPAL: wasm_syscall_result(w, GUEST_PRINCIPAL); break;
    case RESIDS: wasm_user_resids(w); break;
    case LIMIT: resource_limits(w,s.elf);break;
    case REALTIME: realtime(w, s.elf, s.clock_type, s.clock_table); break;
    case UNSUPPORTED: byte(w, 0); break;
    }
}

void wasm_syscall_body(Writer *w, const Elf *e, unsigned clear_tid, unsigned logical_break, unsigned signal_mask,
                       unsigned clock_type, unsigned clock_table) {
    uint32_t body = begin(w);
    uleb(w, 6);
    uleb(w, 3); byte(w, W_I32); /* address offset, byte cursor; or arena scratch */
    uleb(w, 1); byte(w, W_I64); /* prior mask or MAP_END */
    uleb(w, 1); byte(w, W_I32); /* ARENA_PLACE */
    uleb(w, 1); byte(w, W_I64); /* proposed mask */
    uleb(w, VECTOR_I32_LOCALS); byte(w, W_I32);
    uleb(w, VECTOR_I64_LOCALS); byte(w, W_I64);
    Services s = {e, clear_tid, logical_break, signal_mask, clock_type, clock_table};
    select_service(w);
    for (unsigned k = 0; k <= UNSUPPORTED; ++k) {
        byte(w, END);
        emit_service(w, (enum Service)k, s);
    }
    byte(w, END);
    close_size(w, body);
}
