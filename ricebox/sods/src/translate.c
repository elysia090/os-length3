#include "translate.h"

/* The instance is an owned translation session. Prefer an address identity
   to file offsets: two executable mappings of the same bytes need not have
   the same PC-relative targets. */
static uint8_t input[MAX_INPUT], binary[MAX_OUTPUT];
static Node nodes[MAX_INSNS];
static uint32_t slot[2 * MAX_INSNS], occupied[MAX_INSNS], count, decoded, emitted, functions;
static Elf image;

static uint32_t find_or_add(uint64_t pc) {
    uint64_t h = pc ^ (pc >> 33);
    h *= UINT64_C(0xff51afd7ed558ccd);
    unsigned k = (h ^ (h >> 33)) & (2 * MAX_INSNS - 1);
    while (slot[k]) {
        uint32_t i = slot[k] - 1;
        if (nodes[i].pc == pc)
            return i;
        k = (k + 1) & (2 * MAX_INSNS - 1);
    }
    if (count == MAX_INSNS)
        return UINT32_MAX;
    slot[k] = count + 1;
    occupied[count] = k;
    nodes[count] = (Node){.pc = pc};
    return count++;
}

#define API(name) __attribute__((export_name(name)))
API("input") uint8_t *source_buffer(uint32_t n) { return n <= MAX_INPUT ? input : 0; }
API("output") uint8_t *output_buffer(void) { return binary; }
API("decoded") uint32_t decoded_starts(void) { return decoded; }
API("emitted") uint32_t emitted_starts(void) { return emitted; }
API("blocks") uint32_t block_count(void) { return functions; }

API("translate") uint32_t translate(uint32_t n) {
    if (n > MAX_INPUT || !elf_open(&image, input, n))
        return 0;
    /* A reused compiler clears only the slots inserted by its previous run. */
    for (unsigned i = 0; i < count; ++i)
        slot[occupied[i]] = 0;
    count = decoded = 0;
    if (find_or_add(image.entry) != 0)
        return 0;
    nodes[0].leader = 1;
    for (unsigned i = 0; i < count; ++i) {
        Node *b = &nodes[i];
        uint32_t avail;
        const uint8_t *p = elf_code(&image, b->pc, &avail);
        Insn x = x86_decode(p, avail, b->pc);
        b->insn = x;
        ++decoded;
        if (x.op == ILLEGAL)
            continue;
        if (x.op == JMP || x.op == JZ || x.op == JNZ) {
            b->target = find_or_add(x.value);
            if (b->target == UINT32_MAX)
                return 0;
            nodes[b->target].leader = 1;
        }
        if (x.op != JMP) {
            unsigned known = count;
            b->next = find_or_add(b->pc + x.nbytes);
            if (b->next == UINT32_MAX)
                return 0;
            if (x.op == JZ || x.op == JNZ || b->next < known)
                nodes[b->next].leader = 1;
        }
    }
    functions = 0;
    for (unsigned i = 0; i < count; ++i)
        if (nodes[i].leader)
            nodes[i].function = 1 + functions++;
    emitted = 0;
    uint32_t bytes = wasm_module(binary, MAX_OUTPUT, &image, nodes, count, functions, &emitted);
    return emitted == decoded ? bytes : 0;
}
