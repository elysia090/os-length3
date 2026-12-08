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
void wasm_region_contains(Writer *w, uint64_t lo, uint64_t hi) {
    op_index(w, LOCAL_GET, 0);
    i64(w, lo);
    byte(w, I64_GEU);
    op_index(w, LOCAL_GET, 0);
    i64(w, hi);
    byte(w, I64_LTU);
    byte(w, I32_AND);
    op_index(w, LOCAL_GET, 1);
    i64(w, hi);
    op_index(w, LOCAL_GET, 0);
    byte(w, I64_SUB);
    byte(w, I64_LEU);
    byte(w, I32_AND);
}
static void range(Writer *w, uint64_t lo, uint64_t hi, uint32_t physical, unsigned flags) {
    wasm_region_contains(w, lo, hi);
    op_index(w, LOCAL_GET, 2);
    i32(w, flags);
    byte(w, I32_AND);
    op_index(w, LOCAL_GET, 2);
    byte(w, I32_EQ);
    byte(w, I32_AND);
    begin_if(w);
    op_index(w, LOCAL_GET, 0);
    i64(w, lo);
    byte(w, I64_SUB);
    byte(w, I32_WRAP);
    if (physical) {
        i32(w, physical);
        byte(w, I32_ADD);
    }
    byte(w, RETURN);
    byte(w, END);
}
static void segment_tree(Writer *w, const Elf *e, unsigned first, unsigned end, RegionEmitter leaf) {
    if (end - first == 1) {
        const Segment *s = &e->load[first];
        leaf(w, s->va, s->va + s->memsz, s->va - e->base, s->flags);
        return;
    }
    unsigned mid = first + (end - first) / 2;
    op_index(w, LOCAL_GET, 0);
    i64(w, e->load[mid].va);
    byte(w, I64_LTU);
    begin_if(w);
    segment_tree(w, e, first, mid, leaf);
    byte(w, ELSE);
    segment_tree(w, e, mid, end, leaf);
    byte(w, END);
}
void wasm_visit_regions(Writer *w, const Elf *e, RegionEmitter leaf) {
    leaf(w, STACK_VA, STACK_VA + STACK_BYTES, stack_offset(e), 6);
    segment_tree(w, e, 0, e->count, leaf);
}
void wasm_offset_body(Writer *w, const Elf *e) {
    uint32_t body = begin(w);
    uleb(w, 0);
    wasm_visit_regions(w, e, range);
    i32(w, UINT32_MAX);
    byte(w, END);
    close_size(w, body);
}

/* Linux x86-64 takes int syscall numbers and unsigned-int file descriptors;
   neither width applies to pointers or byte counts. */
static void abi_u32_is(Writer *w, unsigned reg, uint32_t value) {
    op_index(w, GET, reg);
    byte(w, I32_WRAP);
    i32(w, value);
    byte(w, I32_EQ);
}
void wasm_syscall(Writer *w, uint64_t next) {
    enum { RAX = 0, RCX = 1, RDX = 2, RSI = 6, RDI = 7, R11 = 11, FLAGS = 16, OFFSET = 3 };
    const_register(w, RCX, next);
    op_index(w, GET, FLAGS);
    op_index(w, SET, R11);
    abi_u32_is(w, RAX, 60);
    abi_u32_is(w, RAX, 231);
    byte(w, I32_OR);
    begin_if(w);
    op_index(w, GET, RDI);
    byte(w, I32_WRAP);
    i32(w, 255);
    byte(w, I32_AND);
    byte(w, RETURN);
    byte(w, END);
    abi_u32_is(w, RAX, 1);
    byte(w, 0x45);
    trap_if(w);
    abi_u32_is(w, RDI, 1);
    abi_u32_is(w, RDI, 2);
    byte(w, I32_OR);
    begin_if(w);
    op_index(w, GET, RDX);
    byte(w, I64_EQZ);
    begin_if(w);
    const_register(w, RAX, 0);
    byte(w, ELSE);
    op_index(w, GET, RSI);
    op_index(w, GET, RDX);
    i32(w, 4);
    op_index(w, W_CALL, ADDRESS);
    op_index(w, 0x22, OFFSET);
    i32(w, UINT32_MAX);
    byte(w, I32_EQ);
    begin_if(w);
    const_register(w, RAX, (uint64_t)-14);
    byte(w, ELSE);
    op_index(w, GET, RDI);
    byte(w, I32_WRAP);
    op_index(w, LOCAL_GET, OFFSET);
    op_index(w, GET, RDX);
    byte(w, I32_WRAP);
    op_index(w, W_CALL, IO_WRITE);
    byte(w, 0xac);
    op_index(w, SET, RAX); /* sign-extend the transport result */
    byte(w, END);
    byte(w, END);
    byte(w, ELSE);
    const_register(w, RAX, (uint64_t)-9);
    byte(w, END);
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
    i32(w, stack_top(e));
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
    enum { ARGC, ENVC, SIZE, COUNT, STRING, SP, I, LEN, VECTOR, AUX, RSP = 4 };
    unsigned pairs = e->has_phdr ? 6 : 3;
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
    i32(w, stack_top(e));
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
    i32(w, stack_top(e));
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
    aux(w, AUX, a, 0, 0);
    stack_va(w, e, SP);
    op_index(w, SET, RSP);
    tail(w, entry);
    byte(w, END);
    close_size(w, body);
}
