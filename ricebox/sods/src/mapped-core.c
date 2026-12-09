#include "wasm.h"

/* All mapped dispatch metadata is private to this Wasm instance, not guest
   RAM. The Linux VM revokes a generation; its execution owner drops these
   bindings before another block can run. Hits never call a JS PC lookup. */
static void magic(Writer *w) {
    const uint8_t b[] = {0,97,115,109,1,0,0,0};
    for (unsigned i=0;i<sizeof(b);++i) byte(w,b[i]);
}
static void sig(Writer *w, unsigned n, const uint8_t *args, unsigned result) {
    byte(w,0x60); uleb(w,n);
    for (unsigned i=0;i<n;++i) byte(w,args[i]);
    uleb(w,result!=0); if (result) byte(w,result);
}
static void exp(Writer *w, const char *label, unsigned kind, unsigned id) {
    name(w,label); byte(w,kind); uleb(w,id);
}
static void mut(Writer *w, unsigned type) {
    byte(w,type); byte(w,1); if (type==W_I64) i64(w,0); else i32(w,0); byte(w,END);
}
enum { DISPATCH, PROBE, SERVICE, RSP = 0, PC, POP, FUEL };
enum { BUCKETS = 65536, INDEX_PAGES = BUCKETS * 8 / 65536 };
static void load32(Writer *w, unsigned off) { byte(w,0x28); uleb(w,2); uleb(w,off); }

/* A zero slot is the terminal empty bucket (PC zero is not a sentinel). The owner refuses new block
   installations at 1/2 load, so even a chain of collisions terminates. */
static void probe_body(Writer *w) {
    uint32_t b=begin(w); uleb(w,1); uleb(w,1); byte(w,W_I32); /* key parameter, byte-offset local */
    op_index(w,LOCAL_GET,0); op_index(w,LOCAL_GET,0); i32(w,16); byte(w,0x76); byte(w,0x73);
    i32(w,0x9e3779b1); byte(w,0x6c); i32(w,BUCKETS-1); byte(w,0x71);
    i32(w,3); byte(w,0x74); op_index(w,LOCAL_SET,1);
    byte(w,0x03); byte(w,0x40);
    op_index(w,LOCAL_GET,1); load32(w,4); byte(w,0x45);
    op_index(w,LOCAL_GET,1); load32(w,0); op_index(w,LOCAL_GET,0); byte(w,0x46); byte(w,0x72);
    begin_if(w); op_index(w,LOCAL_GET,1); byte(w,RETURN); byte(w,END);
    op_index(w,LOCAL_GET,1); i32(w,8); byte(w,0x6a); i32(w,8*BUCKETS-1); byte(w,0x71);
    op_index(w,LOCAL_SET,1); op_index(w,0x0c,0); byte(w,END);
    byte(w,0); byte(w,END); close_size(w,b);
}
static void dispatch_body(Writer *w) {
    uint32_t b=begin(w); uleb(w,1); uleb(w,1); byte(w,W_I32);
    op_index(w,LOCAL_GET,0); op_index(w,SET,PC); op_index(w,LOCAL_GET,1); op_index(w,SET,POP);
    op_index(w,GET,FUEL); byte(w,0x45);
    begin_if(w); i32(w,(uint32_t)-4); byte(w,RETURN); byte(w,END);
    op_index(w,GET,FUEL); i32(w,1); byte(w,0x6b); op_index(w,SET,FUEL);
    op_index(w,LOCAL_GET,0); i64(w,UINT64_C(1)<<32); byte(w,I64_LTU);
    begin_if(w);
    op_index(w,LOCAL_GET,0); byte(w,I32_WRAP); op_index(w,0x10,PROBE); load32(w,4); op_index(w,0x22,2);
    begin_if(w);
    /* A RET pop is committed only after this exact target has an executable
       binding. A miss or scheduler yield retains it, without popping twice. */
    op_index(w,GET,RSP); op_index(w,LOCAL_GET,1); byte(w,I64_FROM_BOOL); byte(w,I64_ADD); op_index(w,SET,RSP);
    op_index(w,LOCAL_GET,2); op_index(w,0x13,0); uleb(w,0);
    byte(w,END); byte(w,END);
    i32(w,(uint32_t)-2); byte(w,END); close_size(w,b);
}
uint32_t wasm_mapped_core(uint8_t *out, uint32_t cap) {
    Writer w0={.p=out,.cap=cap},*w=&w0; magic(w);
    uint32_t s=section(w,1); uleb(w,3); sig(w,0,0,W_I32);
    sig(w,2,(uint8_t[]){W_I64,W_I32},W_I32); sig(w,1,(uint8_t[]){W_I32},W_I32); close_size(w,s);
    s=section(w,2); uleb(w,1); name(w,"regs"); name(w,"g4"); byte(w,3); byte(w,W_I64); byte(w,1); close_size(w,s);
    s=section(w,3); uleb(w,3); uleb(w,1); uleb(w,2); uleb(w,0); close_size(w,s);
    s=section(w,4); uleb(w,1); byte(w,0x70); byte(w,1); uleb(w,1); uleb(w,BUCKETS/2+1); close_size(w,s);
    s=section(w,5); uleb(w,1); byte(w,1); uleb(w,INDEX_PAGES); uleb(w,INDEX_PAGES); close_size(w,s);
    s=section(w,6); uleb(w,3); mut(w,W_I64); mut(w,W_I32); mut(w,W_I32); close_size(w,s);
    s=section(w,7); uleb(w,8); exp(w,"dispatch",0,DISPATCH); exp(w,"probe",0,PROBE);
    exp(w,"service",0,SERVICE); exp(w,"table",1,0); exp(w,"index",2,0);
    exp(w,"pc",3,PC); exp(w,"pop",3,POP); exp(w,"fuel",3,FUEL); close_size(w,s);
    s=section(w,10); uleb(w,3); dispatch_body(w); probe_body(w);
    uint32_t b=begin(w); uleb(w,0); i32(w,(uint32_t)-3); byte(w,END); close_size(w,b);
    close_size(w,s);
    return w->failed ? 0 : w->at;
}

/* The existing checked REP implementation operates on this VM's own RAM
   and registers. Its only extra input is the current permitted physical span. */
uint32_t wasm_mapped_strings(uint8_t *out, uint32_t cap) {
    Writer w0={.p=out,.cap=cap,.fragment=1},*w=&w0; magic(w);
    uint32_t s=section(w,1); uleb(w,2);
    sig(w,4,(uint8_t[]){W_I64,W_I64,W_I32,W_I32},W_I64); sig(w,1,(uint8_t[]){W_I32},0); close_size(w,s);
    s=section(w,2); uleb(w,2+INPUT_LENGTHS+1);
    name(w,"space"); name(w,"span"); byte(w,0); uleb(w,0);
    name(w,"space"); name(w,"memory"); byte(w,2); byte(w,0); uleb(w,0);
    for (unsigned j=0;j<GLOBAL_COUNT;++j) if (j<INPUT_LENGTHS || j==FS_BASE) {
        name(w,"regs"); slot_name(w,'g',j); byte(w,3); byte(w,W_I64); byte(w,1);
    }
    close_size(w,s); s=section(w,3); uleb(w,2); uleb(w,1); uleb(w,1); close_size(w,s);
    s=section(w,7); uleb(w,1); exp(w,"repeat",0,1); close_size(w,s);
    s=section(w,10); uleb(w,2); wasm_repeat_body(w,0,1); wasm_repeat_move(w,0); close_size(w,s);
    return w->failed ? 0 : w->at;
}
