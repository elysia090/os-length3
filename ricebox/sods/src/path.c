#include "namespace.h"

/* A name component is consumed once, through its directory's byte trie.
   No hash-only equality, path re-read, host lookup or ".." escape. Offset
   checks are amortized across readable chunks. Sibling edge visits are bounded
   by the number of children in the admitted directory, not by host files. */
enum { POS=6,NODE=7,STATE=8,EDGE=9,EDGE_REC=10,CH=11,LEFT=12,REC=PATH_RESULT,ERROR=14,CHECK_SEARCH=15,ACCESS=16,COMPONENT=17,PATH_PTR=5 };
enum { TEE=0x22, EQZ=0x45, EQ=0x46, ADD=0x6a, SUB=0x6b, MUL=0x6c, AND=0x71, OR=0x72, SHL=0x74 };
static void get(Writer *w,unsigned i){op_index(w,LOCAL_GET,i);}
static void set(Writer *w,unsigned i){op_index(w,LOCAL_SET,i);}
static void init(Writer *w,unsigned i,unsigned v){i32(w,v);set(w,i);}
static void load(Writer *w,unsigned width,uint32_t off) {
    byte(w,width==1?0x2d:width==2?0x2f:0x28);uleb(w,0);uleb(w,off);
}
static void record(Writer *w,const Elf *e) {
    get(w,NODE);i32(w,NS_RECORD);byte(w,MUL);i32(w,ns_nodes(e));byte(w,ADD);set(w,REC);
}
static void state_field(Writer *w,const Elf *e,unsigned width,unsigned off) {
    get(w,STATE);i32(w,2);byte(w,SHL);load(w,width,ns_states(e)+off);
}
static void fail_if(Writer *w,int err) { begin_if(w);wasm_syscall_result(w,err);byte(w,END); }
static void unsupported_if(Writer *w) { begin_if(w);byte(w,0);byte(w,END); }
/* The pathname must be accessible through its NUL before any lookup
   result is returned. A positive pending code denotes an unknown grant, not a Linux errno. */
static void lookup_error(Writer *w) {
    get(w,ERROR);i32(w,1);byte(w,EQ);unsupported_if(w);
    get(w,ERROR);byte(w,0xac);op_index(w,SET,0);i32(w,UINT32_MAX);byte(w,RETURN);
}
static void input(Writer *w,unsigned n) {
    get(w,PATH_PTR);get(w,POS);byte(w,I64_FROM_BOOL);byte(w,I64_ADD);
    i64(w,n);i32(w,4);op_index(w,0x10,ADDRESS);op_index(w,TEE,0);
    i32(w,UINT32_MAX);byte(w,EQ);
}
static void next_byte(Writer *w) {
    get(w,POS);i32(w,4096);byte(w,EQ);fail_if(w,-36);
    get(w,LEFT);byte(w,EQZ);begin_if(w);
    /* Nine bytes cover the ordinary controlling-device name in one probe.
       A short mapping falls back to its first byte; never load past NUL. */
    input(w,9);begin_if(w);
    input(w,1);fail_if(w,-14);init(w,LEFT,1);
    byte(w,0x05);init(w,LEFT,9);byte(w,END);byte(w,END);
    get(w,0);load(w,1,0);set(w,CH);get(w,0);i32(w,1);byte(w,ADD);set(w,0);
    get(w,LEFT);i32(w,1);byte(w,SUB);set(w,LEFT);get(w,POS);i32(w,1);byte(w,ADD);set(w,POS);
}
void wasm_path(Writer *w,const Elf *e) {
    init(w,CHECK_SEARCH,1);init(w,COMPONENT,0);init(w,ERROR,0);init(w,POS,0);init(w,LEFT,0);init(w,NODE,NS_ROOT);record(w,e);get(w,REC);load(w,4,NODE_TRIE);set(w,STATE);
    byte(w,0x02);byte(w,0x40);byte(w,0x03);byte(w,0x40);
    next_byte(w);
    /* Linux has acquired the whole pathname before resolution. Drain a
       failed lookup to NUL, so a bad tail is still EFAULT, not ENOENT. */
    get(w,ERROR);begin_if(w);get(w,CH);op_index(w,0x0d,1);
    lookup_error(w);byte(w,END);
    /* An absolute path ignores dirfd. A relative non-cwd descriptor
       currently names either a non-directory private slot or no slot. */
    get(w,ACCESS);get(w,POS);i32(w,1);byte(w,EQ);byte(w,AND);begin_if(w);
    get(w,CH);i32(w,'/');byte(w,0x47);op_index(w,GET,7);byte(w,I32_WRAP);i32(w,-100);byte(w,0x47);byte(w,AND);
    get(w,CH);byte(w,EQZ);byte(w,EQZ);byte(w,AND);begin_if(w);
    wasm_dirfd_error(w,e);set(w,ERROR);op_index(w,0x0c,2);
    byte(w,END);byte(w,END);
    get(w,CH);byte(w,EQZ);get(w,CH);i32(w,'/');byte(w,EQ);byte(w,OR);begin_if(w);
    get(w,CH);byte(w,EQZ);get(w,POS);i32(w,1);byte(w,EQ);byte(w,AND);fail_if(w,-2);
    state_field(w,e,1,2);op_index(w,TEE,NODE);byte(w,EQZ);begin_if(w);
    /* State zero and a known nonterminal prefix both denote an unresolved
       component. POS includes its delimiter. Decide once, at its end; if an
       earlier component failed, the drain above never changes its error. */
    i32(w,-2);i32(w,1);get(w,REC);load(w,1,NODE_CLOSED);byte(w,0x1b);set(w,ERROR);
    get(w,POS);get(w,COMPONENT);byte(w,SUB);i32(w,256);byte(w,0x4b);
    begin_if(w);init(w,ERROR,-36);byte(w,END);
    get(w,CH);byte(w,EQZ);begin_if(w);lookup_error(w);byte(w,END);
    op_index(w,0x0c,2);byte(w,END);record(w,e);
    get(w,POS);set(w,COMPONENT);
    get(w,CH);byte(w,EQZ);op_index(w,0x0d,2);
    init(w,CHECK_SEARCH,1);get(w,REC);load(w,4,NODE_TRIE);op_index(w,TEE,STATE);byte(w,EQZ);begin_if(w);init(w,ERROR,-20);byte(w,END);op_index(w,0x0c,1);
    byte(w,END);
    /* After the first missing trie edge, no other edge need be read until the delimiter. */
    get(w,STATE);byte(w,EQZ);op_index(w,0x0d,0);
    get(w,CHECK_SEARCH);begin_if(w);
    get(w,REC);load(w,1,NODE_PERMS);i32(w,1);byte(w,AND);byte(w,EQZ);begin_if(w);
    init(w,ERROR,-13);op_index(w,0x0c,2);byte(w,END);
    init(w,CHECK_SEARCH,0);byte(w,END);
    state_field(w,e,2,0);set(w,EDGE);
    byte(w,0x03);byte(w,0x40);
    get(w,EDGE);byte(w,EQZ);begin_if(w);
    init(w,STATE,0);op_index(w,0x0c,2);byte(w,END);get(w,EDGE);i32(w,3);byte(w,SHL);op_index(w,TEE,EDGE_REC);
    load(w,1,ns_edges(e)+4);get(w,CH);byte(w,EQ);begin_if(w);
    get(w,EDGE_REC);load(w,2,ns_edges(e)+2);set(w,STATE);op_index(w,0x0c,2);byte(w,END);
    get(w,EDGE_REC);load(w,2,ns_edges(e));set(w,EDGE);op_index(w,0x0c,0);
    byte(w,END);byte(w,END);byte(w,END);
}
void wasm_path_service(Writer *w,const Elf *e) {
    op_index(w,GET,0);byte(w,I32_WRAP);i32(w,2);byte(w,EQ);begin_if(w);
    wasm_open_before(w,e);byte(w,END);
    op_index(w,GET,0);byte(w,I32_WRAP);i32(w,439);byte(w,EQ);op_index(w,TEE,ACCESS);begin_if(w);
    op_index(w,GET,2);byte(w,I32_WRAP);i32(w,~7u);byte(w,AND);fail_if(w,-22);
    op_index(w,GET,10);byte(w,I32_WRAP);i32(w,~0x1300u);byte(w,AND);fail_if(w,-22);
    /* AT_EACCESS selects equal real/effective credentials. AT_EMPTY_PATH
       and explicit no-follow are different capabilities, not aliases. */
    op_index(w,GET,10);byte(w,I32_WRAP);i32(w,0x1100);byte(w,AND);unsupported_if(w);
    op_index(w,GET,6); set(w,PATH_PTR);
    byte(w,0x05);op_index(w,GET,7);set(w,PATH_PTR);byte(w,END);
    wasm_path(w,e);
    get(w,ACCESS);begin_if(w);
    get(w,REC);load(w,1,NODE_PERMS);i32(w,~0u);byte(w,0x73);
    op_index(w,GET,2);byte(w,I32_WRAP);byte(w,AND);fail_if(w,-13);
    op_index(w,GET,2);byte(w,I32_WRAP);i32(w,2);byte(w,AND);
    get(w,REC);load(w,1,NODE_KIND);i32(w,NS_TTY);byte(w,0x47);byte(w,0x6c);fail_if(w,-30);
    wasm_syscall_result(w,0);byte(w,END);
    op_index(w,GET,0);byte(w,I32_WRAP);i32(w,2);byte(w,EQ);begin_if(w);
    wasm_open_node(w,e);byte(w,END);
    get(w,REC);i32(w,NODE_STAT);byte(w,ADD);set(w,REC);
    wasm_user_dynamic_record(w,6,REC,NS_STAT);
    wasm_syscall_result(w,0);
}
