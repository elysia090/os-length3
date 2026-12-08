#include "wasm.h"

/* A fragment contains only machine code. It imports the original process
   memory, register globals and Wasm services; it has no data, start function,
   fresh stack, copy of the CPU state, or host instruction callback. */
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

uint32_t wasm_fragment(uint8_t *out, uint32_t cap, const Elf *e, const Node *nodes,
                       const uint16_t *order, unsigned count, uint64_t end, unsigned mask, int wide) {
    Writer writer = {.p=out,.cap=cap,.fragment=1,.wide_quotient=5}, *w = &writer;
    const uint8_t magic[] = {0,97,115,109,1,0,0,0};
    for (unsigned i = 0; i < sizeof(magic); ++i) byte(w, magic[i]);
    uint32_t s = section(w, 1); uleb(w, 4+wide);
    signature(w, 2, (uint8_t[]){W_I64,W_I32}, W_I32);
    signature(w, 3, (uint8_t[]){W_I64,W_I64,W_I32}, W_I32);
    signature(w, 0, 0, W_I32);
    signature(w, 1, (uint8_t[]){W_I32}, 0);
    if (wide) wasm_quotient_type(w);
    close_size(w, s);
    s = section(w, 2); uleb(w, 5 + INPUT_LENGTHS + 1 + 2u*(unsigned)__builtin_popcount(mask));
    import_function(w, "dispatch", TO_ENTRY); import_function(w, "address", TO_ADDRESS);
    import_function(w, "service", TO_SERVICE); import_function(w, "repeat", TO_REPEAT);
    name(w, "cpu"); name(w, "memory"); byte(w, 2); byte(w, 0); uleb(w, 0);
    for (unsigned j = 0; j < GLOBAL_COUNT; ++j) {
        if (j >= INPUT_LENGTHS && j != FS_BASE) continue;
        name(w, "cpu"); slot_name(w, 'g', j); byte(w, 3);
        byte(w, W_I64); byte(w, 1);
    }
    for (unsigned r = 0; r < 16; ++r) if (mask & (1u << r))
        for (unsigned h = 0; h < 2; ++h) {
            name(w, "lanes"); slot_name(w, 'x', 2*r+h); byte(w, 3);
            byte(w, W_I64); byte(w, 1);
        }
    close_size(w, s);
    s = section(w, 3); uleb(w, 1+wide); uleb(w, TO_SERVICE); if (wide) uleb(w,4); close_size(w, s);
    s = section(w, 7); uleb(w, 1); name(w, "entry"); byte(w, 0); uleb(w, 4); close_size(w, s);
    s = section(w, 10); uleb(w, 1+wide);
    uint32_t b = begin(w);
    uleb(w, 2); uleb(w, 3); byte(w, W_I64); uleb(w, 1); byte(w, W_I32);
    for (unsigned i = 0; i < count; ++i) {
        const Node *n = &nodes[order[i]];
        const Insn *x = &n->insn;
        uint64_t next = n->pc + x->nbytes;
        switch (x->op) {
        case ILLEGAL: byte(w, 0); goto done;
        case JCC:
            wasm_condition(w, x->cc); begin_if(w); go(w, x->value); byte(w, END);
            go(w, next); goto done;
        case JMP: go(w, x->value); goto done;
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
    return w->failed ? 0 : w->at;
}
