#include "translate.h"

/* The instance is an owned translation session. Prefer an address identity
   to file offsets: two executable mappings of the same bytes need not have
   the same PC-relative targets. */
static uint8_t input[MAX_INPUT], binary[MAX_OUTPUT];
static Node nodes[MAX_INSNS];
static uint32_t count, decoded, emitted, functions, searches, target_steps;
static Elf image;

static uint32_t find_or_add(uint64_t pc, uint8_t segment) {
    if (pc < image.base || pc >= image.end)
        return FAULT_EDGE;
    StartCursor loc;
    uint32_t found = starts_find(&loc, nodes, count, image.base, pc);
    if (found != UINT32_MAX)
        return found;
    if (!elf_contains_code(&image.load[segment], pc)) {
        ++searches;
        segment = elf_code_segment(&image, pc);
        if (segment == NO_SEGMENT)
            return FAULT_EDGE;
    }
    if (count == MAX_INSNS || !starts_insert(loc, nodes, count, image.base))
        return UINT32_MAX;
    nodes[count] = (Node){.pc = pc, .segment = segment};
    return count++;
}

#define API(name) __attribute__((export_name(name)))
API("input") uint8_t *source_buffer(uint32_t n) { return n <= MAX_INPUT ? input : 0; }
API("output") uint8_t *output_buffer(void) { return binary; }
API("decoded") uint32_t decoded_starts(void) { return decoded; }
API("emitted") uint32_t emitted_starts(void) { return emitted; }
API("blocks") uint32_t block_count(void) { return functions; }
API("segmentSearches") uint32_t segment_searches(void) { return searches; }
API("targetSteps") uint32_t target_trace_steps(void) { return target_steps; }

/* A register JMP has no fallthrough: next links the pending sites until
   their currently reachable direct predecessors have all been decoded.
   It then holds the one-based target-definition witness, not a guest PC. */
static int resolve_pending(uint16_t *pending) {
    while (*pending) {
        unsigned site = *pending - 1;
        Node *b = &nodes[site];
        *pending = (uint16_t)b->pending_link;
        uint64_t addr = 0;
        b->target_definition = register_target(nodes, site, &addr, &target_steps);
        b->target = b->target_definition ? find_or_add(addr, b->segment) : FAULT_EDGE;
        if (b->target == UINT32_MAX)
            return 0;
        if (b->target != FAULT_EDGE)
            nodes[b->target].leader |= BLOCK_START;
    }
    return 1;
}

static uint32_t translate_image(uint32_t n, uint64_t bias, int explicit_bias) {
    if (n > MAX_INPUT || !elf_open(&image, input, n, bias, explicit_bias))
        return 0;
    count = decoded = target_steps = 0;
    starts_reset();
    searches = 1; /* ELF admission located the entry once. */
    if (find_or_add(image.entry, image.entry_segment) != 0)
        return 0;
    nodes[0].leader = BLOCK_START;
    uint16_t returns = 0, pending = 0;
    unsigned continuations = 0;
    unsigned features = 0;
    for (unsigned i = 0; i < count || pending; ++i) {
        if (i == count) {
            if (!resolve_pending(&pending))
                return 0;
            if (i == count)
                break;
        }
        Node *b = &nodes[i];
        const Segment *s = &image.load[b->segment];
        uint32_t d = (uint32_t)(b->pc - s->va);
        Insn x = x86_decode(image.file + s->offset + d, s->filesz - d, b->pc);
        b->insn = x;
        ++decoded;
        if (x.op == ILLEGAL)
            continue;
        if (x.op == REP_STOS)
            features |= NEEDS_REPEAT;
        if (x.op == SYSCALL)
            features |= NEEDS_SYSCALL;
        if (x.op == CALL_INDIRECT)
            features |= NEEDS_INDIRECT_CALL;
        if (xmm_op(x.op))
            features |= xmm_registers(&x) << XMM_MASK_SHIFT;
        if (x.op == JMP_REG) {
            b->pending_link = pending;
            pending = (uint16_t)(i + 1);
            continue;
        }
        if (x.op == RET) {
            features |= NEEDS_RETURN;
            continue; /* No speculative fallthrough beyond a return. */
        }
        if (x.op == JMP || x.op == JCC || x.op == CALL) {
            b->target = find_or_add(x.value, b->segment);
            if (b->target == UINT32_MAX)
                return 0;
            if (b->target != FAULT_EDGE)
                nodes[b->target].leader |= BLOCK_START;
        }
        if (x.op != JMP) {
            unsigned known = count;
            b->next = find_or_add(b->pc + x.nbytes, b->segment);
            if (b->next == UINT32_MAX)
                return 0;
            if (b->next != FAULT_EDGE) {
                Node *next = &nodes[b->next];
                int call = x.op == CALL || x.op == CALL_INDIRECT;
                if (x.op != JCC && !call && x.op != SYSCALL)
                    next->predecessor = next->predecessor ? UINT16_MAX : (uint16_t)(i + 1);
                if (x.op == JCC || b->next < known)
                    next->leader |= BLOCK_START;
                if (call && !(next->leader & AFTER_CALL)) {
                    next->leader |= BLOCK_START | AFTER_CALL;
                    next->right = returns;
                    returns = (uint16_t)(b->next + 1);
                    ++continuations;
                }
            }
        }
    }
    functions = 0;
    /* Images with dynamic CALL expose already emitted block entries as
       potential targets. No speculation over other bytes or pointer data. */
    int indirect = !!(features & NEEDS_INDIRECT_CALL);
    if (indirect) { returns = 0; continuations = 0; }
    for (unsigned i = 0; i < count; ++i)
        if (nodes[i].leader) {
            nodes[i].function = FIRST_BLOCK + functions++;
            if (indirect) {
                nodes[i].right = returns;
                returns = (uint16_t)(i + 1);
                ++continuations;
            }
        }
    emitted = 0;
    if (features & (NEEDS_RETURN | NEEDS_INDIRECT_CALL))
        returns = return_tree(nodes, returns, continuations, image.base);
    uint32_t bytes = wasm_module(binary, MAX_OUTPUT, &image, nodes, count, functions, &emitted,
                                 features, returns);
    return emitted == decoded ? bytes : 0;
}

/* A fixed default makes a repeatable process profile; it is not randomized
   Linux ASLR. ET_EXEC keeps its linker-assigned placement in either case. */
API("translate") uint32_t translate(uint32_t n) {
    return translate_image(n, UINT64_C(0x0000555500000000), 0);
}
API("translateAt") uint32_t translate_at(uint32_t n, uint64_t bias) {
    return translate_image(n, bias, 1);
}
