#include "wasm.h"

/* Each private slot holds its stream identity and a descriptor flag, not a
   host fd. Access modes are properties of the three immutable descriptions.
   A 64-bit occupancy bitmap makes lowest-free-at-or-above a single ctz. */
enum { SOURCE=0, ENTRY=1, DEST=2 }; /* i32 scratch in the process service */
enum { INPUT=1, OUT=2, ERR=3, STREAM_MASK=3, CLOSE_ON_EXEC=4 };
enum { EQZ=0x45, EQ=0x46, GE_U=0x4f, SUB=0x6b, AND=0x71, OR=0x72, SHL=0x74, SHR_U=0x76 };
enum { LOAD8=0x2d, STORE8=0x3a, LOAD64=0x29, STORE64=0x37 };

void wasm_fd_data(Writer *w, const Elf *e) {
    uleb(w,0); i32(w,fd_offset(e)); byte(w,END);
    uleb(w,11); byte(w,7); for (unsigned i=1;i<8;++i) byte(w,0);
    byte(w,INPUT); byte(w,OUT); byte(w,ERR);
}

static void wasm_mem(Writer *w,unsigned op,unsigned align,unsigned offset) {
    byte(w,op); uleb(w,align); uleb(w,offset);
}
static void arg32(Writer *w,unsigned reg) { op_index(w,GET,reg); byte(w,I32_WRAP); }
static void reject_if(Writer *w,int err) {
    begin_if(w); wasm_syscall_result(w,err); byte(w,END);
}
static void return_u32(Writer *w) {
    byte(w,I64_FROM_BOOL); /* i64.extend_i32_u */
    op_index(w,SET,0); i32(w,UINT32_MAX); byte(w,RETURN);
}
/* Snapshot the open entry before any operation can alter either slot. */
static void lookup(Writer *w,const Elf *e) {
    arg32(w,7); op_index(w,0x22,SOURCE);
    i32(w,FD_COUNT); byte(w,GE_U); reject_if(w,-9);
    op_index(w,LOCAL_GET,SOURCE); wasm_mem(w,LOAD8,0,fd_offset(e)+8);
    op_index(w,0x22,ENTRY); byte(w,EQZ); reject_if(w,-9);
}
static void stream(Writer *w) {
    op_index(w,LOCAL_GET,ENTRY); i32(w,STREAM_MASK); byte(w,AND);
}
void wasm_fd_output(Writer *w,const Elf *e) {
    lookup(w,e);
    stream(w); i32(w,1); byte(w,SUB); op_index(w,0x22,ENTRY);
    byte(w,EQZ); reject_if(w,-9); /* input is never writable */
}
static void bitmap(Writer *w,const Elf *e) {
    i32(w,0); wasm_mem(w,LOAD64,3,fd_offset(e));
}
static void bit(Writer *w,unsigned slot) {
    i64(w,1); op_index(w,LOCAL_GET,slot); byte(w,I64_FROM_BOOL); byte(w,0x86); /* i64.shl */
}
static void install(Writer *w,const Elf *e,int from_fcntl) {
    op_index(w,LOCAL_GET,DEST); stream(w);
    if (from_fcntl) { /* Both duplication commands share one free-slot selector. */
        arg32(w,6); i32(w,1030); byte(w,EQ); i32(w,2); byte(w,SHL); byte(w,OR);
    }
    wasm_mem(w,STORE8,0,fd_offset(e)+8);
    i32(w,0); bitmap(w,e); bit(w,DEST); byte(w,I64_OR); wasm_mem(w,STORE64,3,fd_offset(e));
    op_index(w,LOCAL_GET,DEST); return_u32(w);
}
static void find_free(Writer *w,const Elf *e) {
    arg32(w,2); op_index(w,0x22,DEST); i32(w,FD_COUNT); byte(w,GE_U); reject_if(w,-22);
    bitmap(w,e); i64(w,UINT64_MAX); byte(w,I64_XOR);
    i64(w,UINT64_MAX); op_index(w,LOCAL_GET,DEST); byte(w,I64_FROM_BOOL); byte(w,0x86);
    byte(w,I64_AND); byte(w,0x7a); /* i64.ctz, with ctz(0)==64 */
    byte(w,I32_WRAP); op_index(w,0x22,DEST); i32(w,FD_COUNT); byte(w,EQ); reject_if(w,-24);
    install(w,e,1);
}
static void command(Writer *w,unsigned cmd) {
    op_index(w,LOCAL_GET,DEST); i32(w,cmd); byte(w,EQ); begin_if(w);
}
void wasm_fcntl(Writer *w,const Elf *e) {
    lookup(w,e); arg32(w,6); op_index(w,LOCAL_SET,DEST);
    command(w,3); /* F_GETFL: O_RDONLY=0, O_WRONLY=1; no mutable status flags. */
    stream(w); i32(w,INPUT); byte(w,0x47); return_u32(w); byte(w,END);
    command(w,1); /* F_GETFD */
    op_index(w,LOCAL_GET,ENTRY); i32(w,2); byte(w,SHR_U); return_u32(w); byte(w,END);
    command(w,2); /* F_SETFD accepts only FD_CLOEXEC from arg. */
    op_index(w,LOCAL_GET,SOURCE); stream(w);
    arg32(w,2); i32(w,1); byte(w,AND); i32(w,2); byte(w,SHL); byte(w,OR);
    wasm_mem(w,STORE8,0,fd_offset(e)+8); wasm_syscall_result(w,0); byte(w,END);
    op_index(w,LOCAL_GET,DEST); byte(w,EQZ);
    op_index(w,LOCAL_GET,DEST); i32(w,1030); byte(w,EQ); byte(w,OR);
    begin_if(w); find_free(w,e); byte(w,END); /* F_DUPFD / F_DUPFD_CLOEXEC */
    byte(w,0); /* No faked status changes, locks or owners. */
}
void wasm_dup2(Writer *w,const Elf *e) {
    lookup(w,e);
    arg32(w,6); op_index(w,0x22,DEST); i32(w,FD_COUNT); byte(w,GE_U); reject_if(w,-9);
    op_index(w,LOCAL_GET,DEST); op_index(w,LOCAL_GET,SOURCE); byte(w,EQ);
    begin_if(w); op_index(w,LOCAL_GET,DEST); return_u32(w); byte(w,END); /* flags unchanged */
    install(w,e,0);
}
void wasm_close(Writer *w,const Elf *e) {
    lookup(w,e); op_index(w,LOCAL_GET,SOURCE); i32(w,0); wasm_mem(w,STORE8,0,fd_offset(e)+8);
    i32(w,0); bitmap(w,e); bit(w,SOURCE); i64(w,UINT64_MAX); byte(w,I64_XOR);
    byte(w,I64_AND); wasm_mem(w,STORE64,3,fd_offset(e)); wasm_syscall_result(w,0);
}

void wasm_pipe_ioctl(Writer *w,const Elf *e) {
    lookup(w,e); /* An absent descriptor is EBADF, before considering command or pointer. */
    arg32(w,6); i32(w,0x5413); byte(w,EQ); /* TIOCGWINSZ on a nonterminal stream. */
    begin_if(w); wasm_syscall_result(w,-25); byte(w,END);
    byte(w,0); /* Other commands may be meaningful even for a pipe. */
}

/* Recognize the one named device in this profile. In a single mapping its
   eight-byte name and NUL need one permission lookup and no staging copy.
   At a seam, consume only the required bytes; an inaccessible byte in a
   matching prefix is EFAULT. An unknown name is unsupported, not ENOENT. */
static void controlling_terminal_name(Writer *w) {
    static const char name[] = "/dev/tty";
    _Static_assert(sizeof(name) == 9, "packed device name plus NUL");
    uint64_t word=0;
    for (unsigned i=0;i<sizeof(name)-1;++i) word |= (uint64_t)(unsigned char)name[i] << (8*i);
    enum { OFFSET=0, CURSOR=1, EXPECTED=3 };
    op_index(w,GET,7); i64(w,sizeof(name)); i32(w,4); op_index(w,0x10,ADDRESS);
    op_index(w,0x22,OFFSET); i32(w,UINT32_MAX); byte(w,0x47); begin_if(w);
    op_index(w,LOCAL_GET,OFFSET); wasm_mem(w,LOAD64,0,0); i64(w,word); byte(w,0x52);
    op_index(w,LOCAL_GET,OFFSET); wasm_mem(w,LOAD8,0,sizeof(name)-1); byte(w,OR);
    begin_if(w); byte(w,0); byte(w,END);
    byte(w,0x05); /* else: at most nine byte probes, no guest bytes discarded. */
    i32(w,0); op_index(w,LOCAL_SET,CURSOR);
    i64(w,word); op_index(w,LOCAL_SET,EXPECTED);
    byte(w,0x03); byte(w,0x40);
    op_index(w,GET,7); op_index(w,LOCAL_GET,CURSOR); byte(w,I64_FROM_BOOL); byte(w,I64_ADD);
    i64(w,1); i32(w,4); op_index(w,0x10,ADDRESS);
    op_index(w,0x22,OFFSET); i32(w,UINT32_MAX); byte(w,EQ); reject_if(w,-14);
    op_index(w,LOCAL_GET,OFFSET); wasm_mem(w,LOAD8,0,0);
    op_index(w,LOCAL_GET,EXPECTED); byte(w,I32_WRAP); i32(w,255); byte(w,AND); byte(w,0x47);
    begin_if(w); byte(w,0); byte(w,END);
    op_index(w,LOCAL_GET,EXPECTED); i64(w,8); byte(w,0x88); op_index(w,LOCAL_SET,EXPECTED);
    op_index(w,LOCAL_GET,CURSOR); i32(w,1); byte(w,0x6a); op_index(w,0x22,CURSOR);
    i32(w,sizeof(name)); byte(w,0x49); op_index(w,0x0d,0);
    byte(w,END); byte(w,END);
}
void wasm_open(Writer *w,const Elf *e) {
    enum { ACCMODE=3, NOCTTY=0x100, NONBLOCK=0x800, LARGEFILE=0x8000, CLOEXEC=0x80000 };
    arg32(w,6); i32(w,~(ACCMODE|NOCTTY|NONBLOCK|LARGEFILE|CLOEXEC)); byte(w,AND);
    arg32(w,6); i32(w,ACCMODE); byte(w,AND); i32(w,ACCMODE); byte(w,EQ); byte(w,OR);
    begin_if(w); byte(w,0); byte(w,END); /* O_PATH notably bypasses device open on Linux. */
    /* On the reference Linux a full table returns EMFILE even for a null
       path. Only check availability: this failing device never installs a slot. */
    bitmap(w,e); i64(w,UINT64_MAX); byte(w,0x51); reject_if(w,-24);
    controlling_terminal_name(w);
    wasm_syscall_result(w,-6); /* No controlling terminal in this guest session. */
}
