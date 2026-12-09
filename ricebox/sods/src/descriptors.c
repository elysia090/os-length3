#include "namespace.h"

/* Each private slot holds its stream identity and a descriptor flag, not a
   host fd. Access modes are properties of the three immutable descriptions.
   A 64-bit occupancy bitmap makes lowest-free-at-or-above a single ctz. */
enum { SOURCE=0, ENTRY=1, DEST=2 }; /* i32 scratch in the process service */
enum { INPUT=1, OUT=2, ERR=3, OBJECT_MASK=127, CLOSE_ON_EXEC=128 };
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
static void object(Writer *w) {
    op_index(w,LOCAL_GET,ENTRY); i32(w,OBJECT_MASK); byte(w,AND);
}
void wasm_fd_output(Writer *w,const Elf *e) {
    lookup(w,e);
    object(w); i32(w,2); byte(w,SUB); op_index(w,0x22,ENTRY);
    i32(w,2);byte(w,GE_U);reject_if(w,-9); /* stdin and immutable files are not writable */
    op_index(w,LOCAL_GET,ENTRY);i32(w,1);byte(w,0x6a);op_index(w,LOCAL_SET,ENTRY);
}
static void bitmap(Writer *w,const Elf *e) {
    i32(w,0); wasm_mem(w,LOAD64,3,fd_offset(e));
}
static void bit(Writer *w,unsigned slot) {
    i64(w,1); op_index(w,LOCAL_GET,slot); byte(w,I64_FROM_BOOL); byte(w,0x86); /* i64.shl */
}
/* File descriptions, unlike fd flags, are shared by duplication. Their
   occupancy has its own bounded bitmap; a free fd guarantees an OFD slot. */
static void describe(Writer *w,const Elf *e) {
    i32(w,4);byte(w,SUB);op_index(w,0x22,OFD_SLOT);i32(w,OFD_BYTES);byte(w,0x6c);
    i32(w,ofd_rows(e));byte(w,0x6a);op_index(w,LOCAL_SET,OFD_ADDR);
}
static void refs(Writer *w,const Elf *e,int add) {
    enum { OBJECT=19, N=20 };
    op_index(w,0x22,OBJECT);i32(w,4);byte(w,GE_U);begin_if(w);
    op_index(w,LOCAL_GET,OBJECT);describe(w,e);
    op_index(w,LOCAL_GET,OFD_ADDR);op_index(w,LOCAL_GET,OFD_ADDR);wasm_mem(w,0x28,2,4);
    i32(w,1);byte(w,add?0x6a:SUB);op_index(w,0x22,N);wasm_mem(w,0x36,2,4);
    if(!add) {
        op_index(w,LOCAL_GET,N);byte(w,EQZ);begin_if(w);
        i32(w,0);i32(w,0);wasm_mem(w,LOAD64,3,ofd_mask(e));bit(w,OFD_SLOT);
        i64(w,UINT64_MAX);byte(w,I64_XOR);byte(w,I64_AND);wasm_mem(w,STORE64,3,ofd_mask(e));
        byte(w,END);
    }
    byte(w,END);
}
static void drop_target(Writer *w,const Elf *e) {
    op_index(w,LOCAL_GET,DEST);wasm_mem(w,LOAD8,0,fd_offset(e)+8);i32(w,OBJECT_MASK);byte(w,AND);refs(w,e,0);
}
static void install(Writer *w,const Elf *e,int from_fcntl) {
    if(!from_fcntl) drop_target(w,e);
    object(w);refs(w,e,1);
    op_index(w,LOCAL_GET,DEST); object(w);
    if (from_fcntl) { /* Both duplication commands share one free-slot selector. */
        arg32(w,6); i32(w,1030); byte(w,EQ); i32(w,7); byte(w,SHL); byte(w,OR);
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
    object(w);i32(w,4);byte(w,GE_U);begin_if(w);
    object(w);describe(w,e);op_index(w,LOCAL_GET,OFD_ADDR);wasm_mem(w,0x28,2,16);return_u32(w);byte(w,END);
    object(w); i32(w,INPUT); byte(w,0x47); return_u32(w); byte(w,END);
    command(w,1); /* F_GETFD */
    op_index(w,LOCAL_GET,ENTRY); i32(w,7); byte(w,SHR_U); return_u32(w); byte(w,END);
    command(w,2); /* F_SETFD accepts only FD_CLOEXEC from arg. */
    op_index(w,LOCAL_GET,SOURCE); object(w);
    arg32(w,2); i32(w,1); byte(w,AND); i32(w,7); byte(w,SHL); byte(w,OR);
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
    lookup(w,e); object(w);refs(w,e,0); op_index(w,LOCAL_GET,SOURCE); i32(w,0); wasm_mem(w,STORE8,0,fd_offset(e)+8);
    i32(w,0); bitmap(w,e); bit(w,SOURCE); i64(w,UINT64_MAX); byte(w,I64_XOR);
    byte(w,I64_AND); wasm_mem(w,STORE64,3,fd_offset(e)); wasm_syscall_result(w,0);
}

void wasm_pipe_ioctl(Writer *w,const Elf *e) {
    lookup(w,e); /* An absent descriptor is EBADF, before considering command or pointer. */
    arg32(w,6); i32(w,0x5413); byte(w,EQ); /* TIOCGWINSZ */
    arg32(w,6); i32(w,0x540f); byte(w,EQ); byte(w,0x72); /* TIOCGPGRP */
    /* Neither terminal query reads or writes the guest pointer on a non-tty. */
    begin_if(w); wasm_syscall_result(w,-25); byte(w,END);
    byte(w,0); /* Other commands may be meaningful even for a pipe. */
}

void wasm_open_before(Writer *w,const Elf *e) {
    enum { ACCMODE=3, NOCTTY=0x100, NONBLOCK=0x800, LARGEFILE=0x8000, CLOEXEC=0x80000 };
    arg32(w,6); i32(w,~(ACCMODE|NOCTTY|NONBLOCK|LARGEFILE|CLOEXEC)); byte(w,AND);
    arg32(w,6); i32(w,ACCMODE); byte(w,AND); i32(w,ACCMODE); byte(w,EQ); byte(w,OR);
    begin_if(w); byte(w,0); byte(w,END); /* O_PATH notably bypasses device open on Linux. */
    /* On the reference Linux a full table returns EMFILE even for a null
       path. Only check availability: this failing device never installs a slot. */
    bitmap(w,e); i64(w,UINT64_MAX); byte(w,0x51); reject_if(w,-24);
}
void wasm_open_node(Writer *w,const Elf *e) {
    op_index(w,LOCAL_GET,PATH_RESULT);wasm_mem(w,LOAD8,0,NODE_KIND);i32(w,NS_TTY);byte(w,EQ);
    begin_if(w);wasm_syscall_result(w,-6);byte(w,END);
    op_index(w,LOCAL_GET,PATH_RESULT);wasm_mem(w,LOAD8,0,NODE_KIND);i32(w,NS_FILE);byte(w,0x47);
    begin_if(w);byte(w,0);byte(w,END); /* Metadata cannot grant an open file. */
    arg32(w,6);i32(w,3);byte(w,AND);begin_if(w);wasm_syscall_result(w,-30);byte(w,END);
    op_index(w,LOCAL_GET,PATH_RESULT);wasm_mem(w,LOAD8,0,NODE_PERMS);i32(w,4);byte(w,AND);byte(w,EQZ);reject_if(w,-13);
    bitmap(w,e);i64(w,UINT64_MAX);byte(w,I64_XOR);byte(w,0x7a);byte(w,I32_WRAP);op_index(w,LOCAL_SET,DEST);
    i32(w,0);wasm_mem(w,LOAD64,3,ofd_mask(e));i64(w,UINT64_MAX);byte(w,I64_XOR);byte(w,0x7a);
    byte(w,I32_WRAP);i32(w,4);byte(w,0x6a);op_index(w,0x22,ENTRY);describe(w,e);
    op_index(w,LOCAL_GET,OFD_ADDR);op_index(w,LOCAL_GET,PATH_RESULT);wasm_mem(w,0x36,2,0);
    op_index(w,LOCAL_GET,OFD_ADDR);i32(w,1);wasm_mem(w,0x36,2,4);
    op_index(w,LOCAL_GET,OFD_ADDR);i64(w,0);wasm_mem(w,STORE64,3,8);
    op_index(w,LOCAL_GET,OFD_ADDR);arg32(w,6);i32(w,0x800);byte(w,AND);i32(w,0x8000);byte(w,OR);wasm_mem(w,0x36,2,16);
    i32(w,0);i32(w,0);wasm_mem(w,LOAD64,3,ofd_mask(e));bit(w,OFD_SLOT);byte(w,I64_OR);wasm_mem(w,STORE64,3,ofd_mask(e));
    op_index(w,LOCAL_GET,DEST);op_index(w,LOCAL_GET,ENTRY);arg32(w,6);i32(w,0x80000);byte(w,AND);
    i32(w,12);byte(w,SHR_U);byte(w,OR);wasm_mem(w,STORE8,0,fd_offset(e)+8);
    i32(w,0);bitmap(w,e);bit(w,DEST);byte(w,I64_OR);wasm_mem(w,STORE64,3,fd_offset(e));
    op_index(w,LOCAL_GET,DEST);return_u32(w);
}

/* All currently open objects are nondirectories. Descriptor validity is
   process-local and applies only to a relative *at path, never an absolute. */
void wasm_dirfd_error(Writer *w,const Elf *e) {
    arg32(w,7);op_index(w,0x22,2);i32(w,FD_COUNT);byte(w,GE_U);
    byte(w,0x04);byte(w,W_I32);i32(w,-9);byte(w,0x05);
    i32(w,-20);i32(w,-9);op_index(w,LOCAL_GET,2);wasm_mem(w,LOAD8,0,fd_offset(e)+8);byte(w,0x1b);
    byte(w,END);
}

void wasm_fd_file(Writer *w,const Elf *e,int seek) {
    lookup(w,e);object(w);i32(w,4);byte(w,0x49);begin_if(w);
    if(seek) wasm_syscall_result(w,-29); /* pipes are not seekable */
    else { object(w);i32(w,INPUT);byte(w,0x47);reject_if(w,-9);byte(w,0); } /* no stdin transport */
    byte(w,END);object(w);describe(w,e);
}
