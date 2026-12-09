#include "wasm.h"

/* A fragment contains only machine code and typed imports; it has no new
   stack, copy of the CPU state, or host instruction callback. Ordinary code
   uses guest memory. Shared branch shapes can only read the image site map. */
enum { TO_ENTRY, TO_ADDRESS, TO_SERVICE, TO_REPEAT };
_Static_assert(TO_ADDRESS == ADDRESS, "memory instructions share the mapping helper's index");

static void signature(Writer *w, unsigned n, const uint8_t *args, int result) {
    byte(w, 0x60); uleb(w, n);
    for (unsigned i = 0; i < n; ++i) byte(w, args[i]);
    uleb(w, result != 0);
    if (result) byte(w, result);
}
static void import_function(Writer *w, const char *key, unsigned type) {
    name(w, "cpu"); name(w, key); byte(w, 0); uleb(w, type);
}
static void go(Writer *w, uint64_t pc) {
    i64(w, pc); i32(w, 0); tail(w, TO_ENTRY);
}

/* Trapped CPUID describes this virtual CPU, not the browser or native host.
   Omit optional ISA extensions that are unavailable (notably BMI, AVX, x87
   state management). A guest cannot use a CPUID leaf to gain access to host
   CPU IDs, an unimplemented XSAVE area, or a new instruction stream. */
static void mapped_cpuid(Writer *w) {
    const uint32_t v[][5] = {
        {0, 1, 0x586c6175, 0x74726956, 0x73646f53}, /* EBX:EDX:ECX = SodsVirtualX */
        {1, 0x600, UINT32_C(1)<<31, (1u<<4)|(1u<<15), 0}, /* hypervisor; TSC, CMOV */
        {0x40000000, 0x40000000, 0x70614d73, 0x4d566465, 0x73646f53},
        {0x80000000, 0x80000001, 0, 0, 0},
        {0x80000001, 0, 0, (1u<<29)|(1u<<20)|(1u<<11), 0} /* long mode, NX, SYSCALL */
    };
    op_index(w,GET,0); byte(w,I32_WRAP); byte(w,I64_FROM_BOOL); op_index(w,LOCAL_SET,0);
    for (unsigned j=0;j<4;++j) const_register(w,j,0);
    for (unsigned i=0;i<sizeof(v)/sizeof(*v);++i) {
        op_index(w,LOCAL_GET,0); i64(w,v[i][0]); byte(w,I64_EQ); begin_if(w);
        for (unsigned j=0;j<4;++j) if (v[i][j+1]) const_register(w,j,v[i][j+1]);
        byte(w,END);
    }
}

static void import_scalar(Writer *w, unsigned j) {
    name(w, "cpu"); slot_name(w, 'g', j); byte(w, 3); byte(w, W_I64); byte(w, 1);
}
static void fragment_header(Writer *w, unsigned mask, int wide, int tsc, int fp,
                            const FragmentGlobals *g, unsigned has_site) {
    const uint8_t magic[] = {0,97,115,109,1,0,0,0};
    for (unsigned i = 0; i < sizeof(magic); ++i) byte(w, magic[i]);
    uint32_t s = section(w, 1); uleb(w, 4+wide+tsc+fp);
    signature(w, 2, (uint8_t[]){W_I64,W_I32}, W_I32);
    signature(w, 3, (uint8_t[]){W_I64,W_I64,W_I32}, W_I32);
    signature(w, 0, 0, W_I32);
    signature(w, 1, (uint8_t[]){W_I32}, 0);
    if (wide) wasm_quotient_type(w);
    if (tsc) signature(w,0,0,W_I64);
    if (fp) signature(w,4,(uint8_t[]){W_I32,W_I64,W_I64,W_I32},W_I64);
    close_size(w, s);
    unsigned function_count = g && g->compact ? g->functions : 4;
    s = section(w, 2); uleb(w, 1 + function_count + !!has_site + tsc + 3*fp + (g ? g->n : INPUT_LENGTHS + 1) + 2u*(unsigned)__builtin_popcount(mask));
    static const char *const functions[]={"dispatch","address","service","repeat"};
    for(unsigned i=0;i<function_count;++i) {
        unsigned f=g && g->compact ? g->fn[i] : i;
        import_function(w,functions[f],f);
    }
    if (tsc) import_function(w,"readTsc",4+wide);
    if (fp) { import_function(w,"fp64",4+wide+tsc); import_function(w,"fpFlags",TO_SERVICE); }
    name(w, has_site ? "site" : "cpu"); name(w, "memory"); byte(w, 2); byte(w, 0); uleb(w, 0);
    if (has_site) { name(w,"site"); name(w,"slot"); byte(w,3); byte(w,W_I32); byte(w,1); }
    if (!g) for (unsigned j = 0; j < GLOBAL_COUNT; ++j) {
        if (j < INPUT_LENGTHS || j == FS_BASE) import_scalar(w, j);
    }
    for (unsigned r = 0; r < 16; ++r) if (mask & (1u << r))
        for (unsigned h = 0; h < 2; ++h) {
            name(w, "lanes"); slot_name(w, 'x', 2*r+h); byte(w, 3);
            byte(w, W_I64); byte(w, 1);
        }
    if (fp) { name(w,"cpu"); name(w,"mxcsr"); byte(w,3);byte(w,W_I64);byte(w,1); }
    if (g) for (unsigned j = 0; j < g->n; ++j) import_scalar(w, g->reg[j]);
    close_size(w, s);
    s = section(w, 3); uleb(w, 1+wide); uleb(w, TO_SERVICE); if (wide) uleb(w,4); close_size(w, s);
    s = section(w, 7); uleb(w, 1); name(w, "entry"); byte(w, 0); uleb(w, function_count+tsc+2*fp); close_size(w, s);
}

static void site_go(Writer *w, unsigned i, uint64_t pc, unsigned edge_count) {
    if (!edge_count) { go(w,pc); return; }
    /* The selected site supplied these target PCs in locals 4 and 5. */
    op_index(w,LOCAL_GET,4+i); i32(w,0); tail(w,TO_ENTRY);
}
/* This grammar contains only register TEST/conditional/unconditional jump.
   It never imports guest memory. Its sole memory is the compiler's private
   image arena; these are its only memory instructions, and all are loads. */
static void materialize_edges(Writer *w,unsigned key,unsigned edge_count) {
    op_index(w,GET,GLOBAL_COUNT); i32(w,UINT16_MAX); byte(w,0x4b); // slot > limit (unsigned)
    begin_if(w); byte(w,0); byte(w,END);
    op_index(w,GET,GLOBAL_COUNT); i32(w,SITE_SHIFT); byte(w,0x76);
    i32(w,2); byte(w,0x74); i32(w,fragment_site_directory()); byte(w,0x6a);
    byte(w,0x28); uleb(w,2); uleb(w,0); op_index(w,0x22,3);
    byte(w,0x45); begin_if(w); byte(w,0); byte(w,END); // absent page
    op_index(w,LOCAL_GET,3); op_index(w,GET,GLOBAL_COUNT);
    i32(w,SITE_PER_PAGE-1); byte(w,0x71); i32(w,SITE_WIDTH);byte(w,0x6c);byte(w,0x6a); op_index(w,LOCAL_SET,3);
    op_index(w,LOCAL_GET,3); byte(w,0x28); uleb(w,2);uleb(w,SITE_KEY_OFFSET);
    i32(w,key); byte(w,0x47); begin_if(w);byte(w,0);byte(w,END);
    for(unsigned j=0;j<edge_count;++j){
        op_index(w,LOCAL_GET,3);byte(w,0x29);uleb(w,3);uleb(w,8*j);op_index(w,LOCAL_SET,4+j);
    }
}
static void fragment_body(Writer *w, const Elf *e, const Node *nodes, const uint16_t *order,
                          unsigned count, uint64_t end, unsigned mask, int wide, unsigned shape) {
    unsigned edge_count=!shape?0:shape==1?1:2;
    uint32_t s = section(w, 10); uleb(w, 1+wide);
    uint32_t b = begin(w);
    uleb(w, 2+!!edge_count); uleb(w, 3); byte(w, W_I64); uleb(w, 1); byte(w, W_I32);
    if (edge_count) { uleb(w,edge_count); byte(w,W_I64); }
    if(edge_count) materialize_edges(w,shape,edge_count);
    for (unsigned i = 0; i < count; ++i) {
        const Node *n = &nodes[order[i]];
        const Insn *x = &n->insn;
        uint64_t next = n->pc + x->nbytes;
        switch (x->op) {
        case ILLEGAL: byte(w, 0); goto done;
        case CPUID: mapped_cpuid(w); break;
        case RDTSC:
            op_index(w,0x10,4); op_index(w,0x22,0);
            byte(w,I32_WRAP); byte(w,I64_FROM_BOOL); op_index(w,SET,0);
            op_index(w,LOCAL_GET,0); i64(w,32); byte(w,0x88); op_index(w,SET,2);
            break;
        case JCC:
            wasm_condition(w, x->cc); begin_if(w); site_go(w,0,x->value,edge_count); byte(w, END);
            site_go(w,1,next,edge_count); goto done;
        case JMP: site_go(w,0,x->value,edge_count); goto done;
        case JMP_REG:
            op_index(w, GET, x->src); i32(w, 0); tail(w, TO_ENTRY); goto done;
        case CALL: wasm_push(w, x, next); go(w, x->value); goto done;
        case CALL_INDIRECT: case JMP_MEM: wasm_indirect_transfer(w, e, x, next, TO_ENTRY); goto done;
        case RET: wasm_ret(w, (unsigned)x->value, TO_ENTRY); goto done;
        default: wasm_linear(w, e, x, next, TO_REPEAT, TO_SERVICE, mask); break;
        }
    }
    go(w, end);
done:
    byte(w, END); close_size(w, b); if (wide) wasm_wide_quotient(w); close_size(w, s);
}

uint32_t wasm_template(uint8_t *out, uint32_t cap, const Elf *e, const Node *nodes,
                       const uint16_t *order, unsigned count, uint64_t end, unsigned mask, int wide, unsigned shape) {
    int tsc=0,fp=0;
    if (!e) for (unsigned i=0;i<count;++i) {
        unsigned op=nodes[order[i]].insn.op;
        tsc |= op==RDTSC; fp |= op>=FP_BINARY && op<=FP_MXCSR;
    }
    Writer writer = {.p=out,.cap=cap,.fragment=1,.wide_quotient=5+tsc+2*fp,.fp_function=4+tsc}, *w = &writer;
    /* Mapped code keeps its original import ABI byte for byte. */
    if (!e) {
        fragment_header(w, mask, wide, tsc, fp, 0, 0);
        fragment_body(w, e, nodes, order, count, end, mask, wide, shape);
        return w->failed ? 0 : w->at;
    }

    /* During the only instruction-emission pass, assign a dense import index
       when a global is used. Only after this pass is the exact header known.
       Move the encoded body once; never parse or emit it a second time. */
    FragmentGlobals globals = {.compact=!wide && !tsc && !fp, .lanes = 2u * (unsigned)__builtin_popcount(mask) + fp + !!shape};
    w->globals = &globals;
    fragment_body(w, e, nodes, order, count, end, mask, wide, shape);
    if (w->failed) return 0;
    uint8_t prefix[2048]; /* fixed ABI: <= 18 CPU globals, 32 XMM lanes, fixed services */
    Writer h = {.p=prefix,.cap=sizeof(prefix)};
    fragment_header(&h, mask, wide, tsc, fp, &globals, shape);
    if (h.failed || h.at > cap - w->at) return 0;
    for (uint32_t i = w->at; i; --i) out[h.at+i-1] = out[i-1];
    for (uint32_t i = 0; i < h.at; ++i) out[i] = prefix[i];
    return h.at + w->at;
}

uint32_t wasm_fragment(uint8_t *out, uint32_t cap, const Elf *e, const Node *nodes,
                       const uint16_t *order, unsigned count, uint64_t end, unsigned mask, int wide) {
    return wasm_template(out,cap,e,nodes,order,count,end,mask,wide,0);
}
