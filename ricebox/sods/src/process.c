#include "wasm.h"

enum {
    W_CALL = 0x10,
    ELSE = 0x05,
    UNREACHABLE = 0x00,
    I32_EQ = 0x46,
    I32_NE = 0x47,
    I32_GTU = 0x4b,
    I32_GEU = 0x4f,
    I32_ADD = 0x6a,
    I32_SUB = 0x6b,
    I32_AND = 0x71,
    I32_OR = 0x72,
    I32_SHL = 0x74
};

static void trap_if(Writer *w) {
    begin_if(w);
    byte(w, UNREACHABLE);
    byte(w, END);
}

static void mem(Writer *w, unsigned op, unsigned alignment, uint32_t off) {
    byte(w, op);
    uleb(w, alignment);
    uleb(w, off);
}

/* ADDRESS(addr:i64, length:i64, permission:i32) -> offset:i32.
   The guest stack is disjoint from the ELF image. A lookup otherwise follows
   a balanced tree of load addresses, not a linear scan at each instruction.
   Each admitted span is checked before narrowing any pointer or count. */
void wasm_region_contains(Writer *w, Region r) {
    op_index(w, LOCAL_GET, 0); region_bound(w, r.lo); byte(w, I64_GEU);
    op_index(w, LOCAL_GET, 0); region_bound(w, r.hi); byte(w, I64_LTU); byte(w, I32_AND);
    op_index(w, LOCAL_GET, 1); region_bound(w, r.hi); op_index(w, LOCAL_GET, 0);
    byte(w, I64_SUB); byte(w, I64_LEU); byte(w, I32_AND);
}
/* Only admitted guest spans become physical offsets. Both the scalar and
   REP emitters use this same process-local base, including after relocation. */
void wasm_region_offset(Writer *w, Region r) {
    op_index(w, LOCAL_GET, 0); i64(w, r.origin); byte(w, I64_SUB); byte(w, I32_WRAP);
    if (r.physical_global || r.physical) {
        if (r.physical_global) op_index(w, GET, r.physical_global); else i32(w, r.physical);
        byte(w, I32_ADD);
    }
}
static void range(Writer *w, Region r) {
    wasm_region_contains(w, r);
    op_index(w, LOCAL_GET, 2); i32(w, r.flags); byte(w, I32_AND);
    op_index(w, LOCAL_GET, 2); byte(w, I32_EQ); byte(w, I32_AND);
    begin_if(w);
    wasm_region_offset(w, r);
    byte(w, RETURN); byte(w, END);
}
static Region fixed_region(uint64_t va, uint64_t end, uint32_t offset, unsigned flags) {
    return (Region){.lo={.constant=va}, .hi={.constant=end}, .origin=va, .physical=offset, .flags=flags};
}
static void heap_regions(Writer *w, const Elf *e, RegionEmitter leaf, unsigned heap) {
    Region r=fixed_region(heap_base(e), 0, 0, 6);
    r.physical_global=heap+HEAP_PHYS;
    /* Both empty guard endpoints equal the heap base. One comparison selects
       a contiguous span; REP cannot jump across a guard in either direction. */
    op_index(w, LOCAL_GET, 0); op_index(w, GET, heap + GUARD_HI); byte(w, I64_LTU);
    begin_if(w);
    r.hi.global=heap+GUARD_LO;
    leaf(w, r);
    byte(w, ELSE);
    r.lo=(Bound){.global=heap+GUARD_HI}; r.hi.global=heap+HEAP_MAPPED;
    leaf(w, r);
    byte(w, END);
}
/* Heap follows the PT_LOADs. The anonymous window is strictly before or
   after that entire envelope. Insert both windows into the existing balanced
   route; its depth does not depend on the number of successful mmaps. */
static uint64_t region_start(const Elf *e, unsigned i, unsigned anon_slot) {
    if (i==anon_slot) return anon_base(e);
    i-=i>anon_slot;
    return i==e->count ? heap_base(e) : e->load[i].va;
}
static void region_tree(Writer *w, const Elf *e, unsigned first, unsigned end,
                        RegionEmitter leaf, unsigned heap, unsigned anon_slot) {
    if (end-first==1) {
        if (first==anon_slot) {
            Region r=fixed_region(anon_base(e),0,0,6);
            r.hi.global=heap+ANON_MAPPED; r.physical_global=heap+ANON_PHYS;
            wasm_anon_runs(w,e,leaf,r); return;
        }
        unsigned i=first-(first>anon_slot);
        if (i==e->count) { heap_regions(w,e,leaf,heap); return; }
        const Segment *s=&e->load[i];
        leaf(w,fixed_region(s->va,s->va+s->memsz,s->va-e->base,s->flags)); return;
    }
    unsigned mid=first+(end-first)/2;
    op_index(w, LOCAL_GET, 0); i64(w, region_start(e,mid,anon_slot)); byte(w, I64_LTU);
    begin_if(w); region_tree(w,e,first,mid,leaf,heap,anon_slot);
    byte(w,ELSE); region_tree(w,e,mid,end,leaf,heap,anon_slot); byte(w,END);
}
void wasm_visit_regions(Writer *w, const Elf *e, RegionEmitter leaf, unsigned heap) {
    leaf(w, fixed_region(STACK_VA, STACK_VA + STACK_BYTES, stack_offset(e), 6));
    unsigned slot=!heap ? UINT32_MAX : anon_base(e)<e->base ? 0 : e->count+1;
    region_tree(w,e,0,e->count+(heap?2:0),leaf,heap,slot);
}
void wasm_offset_body(Writer *w, const Elf *e, unsigned heap) {
    uint32_t body = begin(w);
    if (heap) wasm_anon_locals(w,3); else uleb(w,0);
    wasm_visit_regions(w, e, range, heap);
    i32(w, UINT32_MAX);
    byte(w, END);
    close_size(w, body);
}

/* The host transports a length vector and the string bytes exactly once.
   Guest virtual addresses and stack layout are constructed only here. */
void wasm_strings_body(Writer *w, const Elf *e) {
    uint32_t body = begin(w);
    uleb(w, 0);
    op_index(w, LOCAL_GET, 0);
    i32(w, MAX_STRING_BYTES);
    byte(w, I32_GTU);
    trap_if(w);
    i32(w, stack_top(e) - RANDOM_BYTES); /* Strings end immediately before AT_RANDOM. */
    op_index(w, LOCAL_GET, 0);
    byte(w, I32_SUB);
    byte(w, END);
    close_size(w, body);
}
static void stack_va(Writer *w, const Elf *e, unsigned physical_local) {
    op_index(w, LOCAL_GET, physical_local);
    byte(w, I64_FROM_BOOL);
    i64(w, STACK_VA - stack_offset(e));
    byte(w, I64_ADD);
}
static void add_local(Writer *w, unsigned local, uint32_t delta) {
    op_index(w, LOCAL_GET, local);
    i32(w, delta);
    byte(w, I32_ADD);
    op_index(w, LOCAL_SET, local);
}
static void aux(Writer *w, unsigned frame, unsigned slot, unsigned tag, uint64_t value) {
    op_index(w, LOCAL_GET, frame);
    i64(w, tag);
    mem(w, 0x37, 3, slot * 16);
    op_index(w, LOCAL_GET, frame);
    i64(w, value);
    mem(w, 0x37, 3, slot * 16 + 8);
}
void wasm_start_body(Writer *w, const Elf *e, unsigned entry) {
    enum { ARGC, ENVC, SIZE, RANDOM_LOW, RANDOM_HIGH, COUNT, STRING, SP, I, LEN, VECTOR, AUX, RSP = 4 };
    unsigned pairs = (e->has_phdr ? 7u : 4u) + 4; /* UID/EUID/GID/EGID */
    const uint32_t random = stack_top(e) - RANDOM_BYTES;
    uint32_t body = begin(w);
    uleb(w, 1);
    uleb(w, 7);
    byte(w, W_I32);
    op_index(w, GET, LAUNCHED);
    trap_if(w);
    i32(w, 1);
    op_index(w, SET, LAUNCHED); /* One instance is one process, including failed startup. */
    op_index(w, LOCAL_GET, ARGC);
    byte(w, 0x45);
    trap_if(w); /* profile has an argv[0] */
    op_index(w, LOCAL_GET, ARGC);
    i32(w, MAX_STRINGS);
    byte(w, I32_GTU);
    trap_if(w);
    op_index(w, LOCAL_GET, ENVC);
    i32(w, MAX_STRINGS);
    byte(w, I32_GTU);
    trap_if(w);
    op_index(w, LOCAL_GET, ARGC);
    op_index(w, LOCAL_GET, ENVC);
    byte(w, I32_ADD);
    op_index(w, 0x22, COUNT);
    i32(w, MAX_STRINGS);
    byte(w, I32_GTU);
    trap_if(w);
    op_index(w, LOCAL_GET, SIZE);
    op_index(w, W_CALL, STRING_INPUT);
    op_index(w, LOCAL_SET, STRING);
    /* Entropy is an explicit process input, not part of the translation.
       No scanning the string bytes, auxiliary buffer or additional import. */
    for (unsigned i = 0; i < 2; ++i) {
        i32(w, random);
        op_index(w, LOCAL_GET, RANDOM_LOW + i);
        mem(w, 0x37, 3, 8 * i);
    }
    /* argc, argv[], 0, envp[], 0, auxv[]; the AMD64 psABI requires
       16-byte RSP alignment. The size limits leave at least 128 KiB below. */
    op_index(w, LOCAL_GET, STRING);
    op_index(w, LOCAL_GET, COUNT);
    i32(w, 3 + 2 * pairs);
    byte(w, I32_ADD);
    i32(w, 3);
    byte(w, I32_SHL);
    byte(w, I32_SUB);
    i32(w, ~15u);
    byte(w, I32_AND);
    op_index(w, LOCAL_SET, SP);
    op_index(w, LOCAL_GET, SP);
    op_index(w, LOCAL_GET, ARGC);
    byte(w, I64_FROM_BOOL);
    mem(w, 0x37, 3, 0);
    op_index(w, LOCAL_GET, SP);
    i32(w, 8);
    byte(w, I32_ADD);
    op_index(w, LOCAL_SET, VECTOR);
    byte(w, 0x02);
    byte(w, 0x40); /* block: done */
    byte(w, 0x03);
    byte(w, 0x40); /* loop: once per string, no byte rescan */
    op_index(w, LOCAL_GET, I);
    op_index(w, LOCAL_GET, COUNT);
    byte(w, I32_EQ);
    op_index(w, 0x0d, 1);
    op_index(w, LOCAL_GET, I);
    op_index(w, LOCAL_GET, ARGC);
    byte(w, I32_EQ);
    begin_if(w);
    add_local(w, VECTOR, 8);
    byte(w, END); /* skip argv terminator */
    op_index(w, LOCAL_GET, I);
    i32(w, 2);
    byte(w, I32_SHL);
    mem(w, 0x28, 2, stack_top(e));
    op_index(w, LOCAL_SET, LEN);
    op_index(w, LOCAL_GET, LEN);
    i32(w, random);
    op_index(w, LOCAL_GET, STRING);
    byte(w, I32_SUB);
    byte(w, I32_GEU);
    trap_if(w); /* room for payload and terminating zero */
    op_index(w, LOCAL_GET, VECTOR);
    stack_va(w, e, STRING);
    mem(w, 0x37, 3, 0);
    op_index(w, LOCAL_GET, STRING);
    op_index(w, LOCAL_GET, LEN);
    byte(w, I32_ADD);
    op_index(w, 0x22, STRING);
    i32(w, 0);
    mem(w, 0x3a, 0, 0);
    add_local(w, STRING, 1);
    add_local(w, VECTOR, 8);
    add_local(w, I, 1);
    op_index(w, 0x0c, 0);
    byte(w, END);
    byte(w, END);
    op_index(w, LOCAL_GET, STRING);
    i32(w, random);
    byte(w, I32_NE);
    trap_if(w);
    /* A new instance supplies the null argv/envp words in zeroed stack RAM. */
    op_index(w, LOCAL_GET, SP);
    op_index(w, LOCAL_GET, COUNT);
    i32(w, 3);
    byte(w, I32_ADD);
    i32(w, 3);
    byte(w, I32_SHL);
    byte(w, I32_ADD);
    op_index(w, LOCAL_SET, AUX);
    unsigned a = 0;
    if (e->has_phdr) {
        aux(w, AUX, a++, 3, e->phdr);
        aux(w, AUX, a++, 4, 56);
        aux(w, AUX, a++, 5, e->phnum);
    }
    aux(w, AUX, a++, 6, 4096);
    aux(w, AUX, a++, 9, e->entry);
    for (unsigned tag=11;tag<=14;++tag) aux(w,AUX,a++,tag,GUEST_PRINCIPAL);
    aux(w, AUX, a++, 25, STACK_VA + STACK_BYTES - RANDOM_BYTES);
    aux(w, AUX, a, 0, 0);
    stack_va(w, e, SP);
    op_index(w, SET, RSP);
    tail(w, entry);
    byte(w, END);
    close_size(w, body);
}
