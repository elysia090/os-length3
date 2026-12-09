#include "namespace.h"

/* Only a granted regular file reaches here. Its bytes are immutable; each
   open description owns a signed, nonnegative offset shared only by dup. */
enum { SRC=13, COUNT=16, SIZE=19, POSITION=21 };
static void get(Writer *w,unsigned local){op_index(w,LOCAL_GET,local);}
static void set(Writer *w,unsigned local){op_index(w,LOCAL_SET,local);}
static void load(Writer *w,unsigned wide,unsigned off) {
    byte(w,wide?0x29:0x28);uleb(w,wide?3:2);uleb(w,off);
}
static void position(Writer *w) {get(w,OFD_ADDR);load(w,1,8);}
static void size(Writer *w) {get(w,OFD_ADDR);load(w,0,0);load(w,0,NODE_SIZE);}
static void update(Writer *w) {byte(w,0x37);uleb(w,3);uleb(w,8);}
static void result(Writer *w) {op_index(w,SET,0);i32(w,UINT32_MAX);byte(w,RETURN);}
static void fail(Writer *w,int err) {begin_if(w);wasm_syscall_result(w,err);byte(w,END);}
void wasm_file_read(Writer *w,const Elf *e) {
    wasm_fd_file(w,e,0);
    /* Linux first checks that the whole request is in user space, but need
       not touch mapped memory for zero bytes or a genuine EOF. */
    op_index(w,GET,6);i64(w,TASK_END);byte(w,0x56);
    i64(w,TASK_END);op_index(w,GET,6);byte(w,I64_SUB);op_index(w,GET,2);byte(w,I64_LTU);byte(w,0x72);fail(w,-14);
    position(w);op_index(w,0x22,POSITION);size(w);op_index(w,0x22,SIZE);byte(w,I64_FROM_BOOL);byte(w,I64_GEU);
    op_index(w,GET,2);byte(w,I64_EQZ);byte(w,0x72);begin_if(w);wasm_syscall_result(w,0);byte(w,END);
    get(w,OFD_ADDR);load(w,0,0);load(w,0,NODE_BYTES);get(w,POSITION);byte(w,I32_WRAP);byte(w,0x6a);set(w,SRC);
    get(w,SIZE);get(w,POSITION);byte(w,I32_WRAP);byte(w,0x6b);op_index(w,0x22,COUNT);
    op_index(w,GET,2);byte(w,I32_WRAP);get(w,COUNT);byte(w,I64_FROM_BOOL);op_index(w,GET,2);byte(w,I64_LTU);
    byte(w,0x1b);set(w,COUNT);
    wasm_file_copy(w,6,SRC,COUNT);  /* may complete a prefix at a mapping seam */
    get(w,1);byte(w,0x45);fail(w,-14);
    get(w,OFD_ADDR);get(w,POSITION);get(w,1);byte(w,I64_FROM_BOOL);byte(w,I64_ADD);update(w);
    get(w,1);byte(w,I64_FROM_BOOL);result(w);
}
void wasm_file_seek(Writer *w,const Elf *e) {
    wasm_fd_file(w,e,1);op_index(w,GET,2);byte(w,I32_WRAP);op_index(w,0x22,COUNT);i32(w,3);byte(w,0x4f);
    begin_if(w);byte(w,0);byte(w,END); /* SEEK_DATA/HOLE are outside this file profile. */
    get(w,COUNT);byte(w,0x45);byte(w,0x04);byte(w,W_I64);i64(w,0);byte(w,0x05);
    get(w,COUNT);i32(w,1);byte(w,0x46);byte(w,0x04);byte(w,W_I64);
    position(w);byte(w,0x05);size(w);byte(w,I64_FROM_BOOL);byte(w,END);byte(w,END);
    op_index(w,GET,6);byte(w,I64_ADD);op_index(w,0x22,POSITION);i64(w,0);byte(w,0x53);fail(w,-22);
    get(w,OFD_ADDR);get(w,POSITION);update(w);get(w,POSITION);result(w);
}
