#include "translate.h"

/* The instance is an owned translation session. Prefer an address identity
   to file offsets: two executable mappings of the same bytes need not have
   the same PC-relative targets. */
static uint8_t binary[MAX_OUTPUT];
static Node nodes[MAX_INSNS];
static uint32_t count, decoded, emitted, functions, searches, target_steps;
static Elf image;
static uint32_t initial_count, frontier, units, extra_decoded, extra_emitted, last_slot, bound_slots, last_marker;
static int may_link, userspace;
enum { TEMPLATES = 18 + 4*16*16 };
static uint8_t seen_template[TEMPLATES];
static unsigned last_shape;
typedef struct { uint64_t taken, fall; uint32_t shape, reserved; } Site;
_Static_assert(sizeof(Site)==SITE_WIDTH && __builtin_offsetof(Site,shape)==SITE_KEY_OFFSET,"site memory ABI");
static Site *site_page[(UINT16_MAX+1u)/SITE_PER_PAGE];
static Site *reserve_site(unsigned slot) {
    unsigned p=slot/SITE_PER_PAGE;
    if (!site_page[p]) {
        Site *r=starts_page(SITE_PER_PAGE*sizeof(*r));
        if (!r) return 0;
        for (unsigned i=0;i<SITE_PER_PAGE;++i) r[i]=(Site){0};
        site_page[p]=r;
    }
    return &site_page[p][slot%SITE_PER_PAGE];
}

/* Only one cold straight-line fragment is being emitted at a time. */
static uint16_t order[UNIT_STARTS];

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
API("programHeaders") int program_headers(uint64_t bias, int explicit_bias) {
    /* The deterministic ET_DYN default is a guest placement policy, not host glue. */
    return source_programs(&image, explicit_bias ? bias : UINT64_C(0x555500000000), explicit_bias, binary);
}
API("loadSegments") int load_segments(void) { return source_segments(&image); }
API("output") uint8_t *output_buffer(void) { return binary; }
API("decoded") uint32_t decoded_starts(void) { return decoded; }
API("emitted") uint32_t emitted_starts(void) { return emitted; }
API("blocks") uint32_t block_count(void) { return functions; }
API("frontier") uint32_t deferred_starts(void) { return frontier; }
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

static uint32_t translate_image(int external) {
    userspace = external;
    uint32_t start = source_finish(&image);
    if (!start)
        return 0;
    count = decoded = target_steps = 0;
    for (unsigned j=0;j<TEMPLATES;++j)seen_template[j]=0;
    for(unsigned j=0;j<sizeof(site_page)/sizeof(site_page[0]);++j)site_page[j]=0;
    initial_count = units = extra_decoded = extra_emitted = last_slot = bound_slots = last_marker = 0; may_link = 0;
    starts_reset(start);
    searches = 1; /* ELF admission located the entry once. */
    if (find_or_add(image.entry, image.entry_segment) != 0)
        return 0;
    nodes[0].leader = BLOCK_START;
    uint16_t returns = 0, pending = 0;
    unsigned continuations = 0;
    /* A suspended SYSCALL resumes by exact guest PC, including in cold code. */
    unsigned features = external ? EXTERNAL_SYSCALLS | NEEDS_DYNAMIC_ENTRY : 0;
    /* An enqueued start is an address proof, not an instruction decode.
       Preserve the suffix for on-demand emission instead of walking all
       eventually reachable arms before the first guest instruction. */
    unsigned i = 0;
    for (; i < UNIT_STARTS && (i < count || pending); ++i) {
        if (i == count) {
            if (!resolve_pending(&pending))
                return 0;
            if (i == count)
                break;
        }
        Node *b = &nodes[i];
        const Segment *s = &image.load[b->segment];
        uint32_t d = (uint32_t)(b->pc - s->va);
        Insn x = x86_decode(s->source + d, s->filesz - d, b->pc);
        b->insn = x;
        ++decoded;
        if (x.op == ILLEGAL)
            continue;
        if (x.op == REP_MOVS) features |= NEEDS_REPEAT_MOVE;
        if (x.op == REP_STOS)
            features |= NEEDS_REPEAT;
        if (x.op==UDIV && x.bits==64) features |= NEEDS_WIDE_DIV;
        if (x.op == SYSCALL)
            features |= NEEDS_SYSCALL;
        if (x.op == CALL_INDIRECT || x.op == JMP_MEM)
            features |= NEEDS_DYNAMIC_ENTRY;
        if (x.op == JMP_MEM) continue; /* No statically determined target or fallthrough. */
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
                if (x.op == JCC || (external && x.op == SYSCALL) || b->next < known)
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
    if (pending && !resolve_pending(&pending)) return 0;
    initial_count=i;
    frontier=count-initial_count;
    if (frontier) features|=NEEDS_DYNAMIC_ENTRY;
    functions = 0;
    /* Images with a dynamic control transfer expose already emitted block entries as
       potential targets. No speculation over other bytes or pointer data. */
    int indirect = !!(features & NEEDS_DYNAMIC_ENTRY);
    if (indirect) { returns = 0; continuations = 0; }
    for (i = 0; i < initial_count; ++i)
        if (nodes[i].leader) {
            nodes[i].function = FIRST_BLOCK + functions++;
            if (indirect) {
                nodes[i].right = returns;
                returns = (uint16_t)(i + 1);
                ++continuations;
            }
        }
    /* A CALL already in the root can return to an executable frontier
       before this process has installed its first cold binding. Only these
       statically proven continuations enter the root return lookup. */
    for (i=initial_count;i<count;++i) if (nodes[i].leader & AFTER_CALL) {
        nodes[i].function=FRONTIER_RETURN;
        nodes[i].right=returns;
        returns=(uint16_t)(i+1);
        ++continuations;
    }
    emitted = 0;
    if (features & (NEEDS_RETURN | NEEDS_DYNAMIC_ENTRY))
        returns = return_tree(nodes, returns, continuations, image.base);
    uint32_t bytes = wasm_module(binary, MAX_OUTPUT, &image, nodes, initial_count, functions, &emitted,
                                 features, returns);
    may_link = bytes && emitted == decoded && indirect;
    return emitted == decoded ? bytes : 0;
}

API("translate") uint32_t translate_standalone(void) { return translate_image(0); }
API("translateUserspace") uint32_t translate_userspace(void) { return translate_image(1); }

/* The base/bias, bytes and profile are owned by this compiler instance. The
   caller supplies a full virtual PC, never an ELF offset or host pointer. */
API("canLink") uint32_t can_link(void) { return may_link; }
API("linkedUnits") uint32_t linked_units(void) { return units; }
API("newDecoded") uint32_t cold_decoded(void) { return extra_decoded; }
API("newEmitted") uint32_t cold_emitted(void) { return extra_emitted; }
API("slot") uint32_t completed_slot(void) { return last_slot; }
API("additionalBinding") uint32_t extra_binding(void) { return last_marker; }
static uint16_t allocate_slot(void) {
    return bound_slots < UINT16_MAX ? (uint16_t)++bound_slots : 0;
}

/* Low 16 bits are code; high 16 bits optionally identify a continuation
   marker the requesting PROCESS must possess. Image discovery alone grants
   no authority to return into a fragment another process happened to use. */
API("binding") uint32_t binding(uint64_t pc, uint32_t pop) {
    if (!may_link || pc < image.base || pc >= image.end) return pop ? UINT32_MAX : 0;
    unsigned index = starts_lookup(nodes, count, image.base, pc);
    if (index == UINT32_MAX) return pop ? UINT32_MAX : 0;
    const Node *n = &nodes[index];
    uint32_t code = n->leader & COLD_ENTRY ? n->function : 0;
    if (!pop || (n->leader & AFTER_CALL)) return code;
    return n->leader & COLD_RETURN ? ((uint32_t)n->right << 16) | code : UINT32_MAX;
}

static int terminal(unsigned op) {
    return op == ILLEGAL || op == JMP || op == JMP_REG || op == JMP_MEM || op == JCC ||
           op == CALL || op == CALL_INDIRECT || op == RET;
}

/* Exact small grammar, not a byte hash. Width, GPR and condition together
   determine all operations and imports. Only the edge PC values may vary. */
static unsigned template_key(unsigned n) {
    const Insn *end=&nodes[order[n-1]].insn;
    if (n==1 && end->op==JMP) return 1;
    if (end->op!=JCC) return 0;
    if (n==1) return 2+end->cc;
    if (n!=2) return 0;
    const Insn *t=&nodes[order[0]].insn;
    if (t->op!=ALU_TEST || t->dst!=t->src || t->dst>=16 || end->cc>=16) return 0;
    unsigned width=t->bits==8?0:t->bits==16?1:t->bits==32?2:t->bits==64?3:4;
    if (width==4)return 0;
    return 18+((width*16+t->dst)*16+end->cc);
}

API("templateKey") uint32_t template_id(void) { return last_shape; }
uint32_t fragment_site_directory(void) { return (uint32_t)(uintptr_t)site_page; }

/* An image never reopens its ELF or decodes an existing PC again. An entry
   into an old straight-line interior reuses the decoded instructions to emit
   a separately callable suffix. Warm entries do not call this function. */
static uint32_t compile_entry(uint64_t entry, int share) {
    last_shape=0;
    last_slot = last_marker = 0;
    if (!may_link) return 0;
    unsigned key = binding(entry, 0);
    if (key) { last_slot = key; return 0; }
    uint8_t segment = elf_code_segment(&image, entry);
    if (segment == NO_SEGMENT || units >= MAX_INSNS) return 0;
    uint64_t pc = entry;
    unsigned length = 0, mask = 0; int wide = 0;
    while (length < UNIT_STARTS) {
        uint32_t id = find_or_add(pc, segment);
        if (id == UINT32_MAX) return 0;
        if (id == FAULT_EDGE) break;
        Node *b = &nodes[id];
        if (length && ((id < initial_count && (b->leader & BLOCK_START)) || (b->leader & COLD_ENTRY)))
            break;
        segment = b->segment;
        if (id >= initial_count && !(b->leader & COLD_IR)) {
            const Segment *s = &image.load[segment];
            uint32_t d = (uint32_t)(pc - s->va);
            b->insn = x86_decode(s->source + d, s->filesz - d, pc);
            b->leader |= COLD_IR;
            ++extra_decoded;
        }
        order[length++] = (uint16_t)id;
        const Insn *x = &b->insn;
        if (xmm_op(x->op)) mask |= xmm_registers(x);
        if (x->op==UDIV && x->bits==64) wide=1;
        pc += x->nbytes;
        if (x->op == CALL || x->op == CALL_INDIRECT) {
            uint32_t next = find_or_add(pc, segment);
            if (next == UINT32_MAX) return 0;
            if (next != FAULT_EDGE && !(nodes[next].leader & AFTER_CALL)) {
                Node *continuation = &nodes[next];
                if (!(continuation->leader & COLD_RETURN)) {
                    uint16_t marker = allocate_slot();
                    if (!marker) return 0;
                    continuation->right = marker;
                    continuation->leader |= COLD_RETURN;
                }
                last_marker = continuation->right;
            }
        }
        if (terminal(x->op) || (userspace && x->op == SYSCALL)) break;
    }
    if (!length) return 0;
    unsigned shape=share ? template_key(length) : 0;
    Site *site=shape && bound_slots<UINT16_MAX ? reserve_site(bound_slots+1) : 0;
    if (!site) shape=0;
    int existing=shape && seen_template[shape];
    uint32_t bytes=existing ? 0 : wasm_template(binary, MAX_OUTPUT, &image, nodes, order, length, pc, mask, wide,
                                                shape);
    if (!bytes && !existing) return 0;
    if (shape) {
        last_shape=shape; *site=(Site){.taken=nodes[order[length-1]].insn.value,.fall=pc,.shape=shape}; seen_template[shape]=1;
    }
    uint16_t slot = allocate_slot();
    if (!slot) return 0;
    nodes[order[0]].function = slot;
    nodes[order[0]].leader |= COLD_ENTRY;
    last_slot = slot;
    ++units;
    if (!existing) extra_emitted += length;
    return bytes;
}
API("extend") uint32_t extend(uint64_t pc) { return compile_entry(pc,0); }
API("extendShared") uint32_t extend_shared(uint64_t pc) { return compile_entry(pc,1); }

/* Granted mapped text is at most one bounded basic block, never an implied ELF
   or a grant to adjacent executable bytes. Decode while input occupies the
   output arena; only after recording all instructions may emission overwrite it. */
enum { MAPPED_INSNS = 256, MAPPED_INPUT = MAPPED_INSNS * 15 };
API("mappedCapacity") uint32_t mapped_capacity(void) { return MAPPED_INPUT; }
// A successful block cut at a terminal or the instruction-count cap depends
// only on this source prefix. An illegal/incomplete decode or extent boundary
// depends on the exact supplied window, including its length. A proof contains
// no address authority, and is read synchronously with that one emitted block.
static uint32_t mapped_proof;
API("mappedProof") uint32_t mapped_source_proof(void) { return mapped_proof; }
API("mappedBlock") uint32_t mapped_block(uint64_t pc, uint32_t length) {
    if (!length || length > MAPPED_INPUT || pc >= UINT64_C(1) << 32 ||
        length > (UINT64_C(1) << 32) - pc) return 0;
    unsigned n = 0, off = 0, mask = 0; int wide = 0;
    mapped_proof = 0;
    while (off < length && n < MAPPED_INSNS) {
        Node *b = &nodes[n];
        b->pc = pc + off;
        b->insn = x86_mapped_decode(binary + off, length - off, b->pc);
        const Insn *x = &b->insn;
        order[n] = (uint16_t)n; ++n;
        if (xmm_op(x->op)) mask |= xmm_registers(x);
        if (x->op == UDIV && x->bits == 64) wide = 1;
        off += x->nbytes;
        if (terminal(x->op) || x->op == SYSCALL) break;
    }
    const Insn *last = &nodes[n-1].insn;
    int bounded = last->op != ILLEGAL && (terminal(last->op) || last->op == SYSCALL || n == MAPPED_INSNS);
    mapped_proof = bounded ? off : (UINT32_C(0x80000000) | length);
    return wasm_fragment(binary, MAX_OUTPUT, 0, nodes, order, n, pc + off, mask, wide);
}
API("mappedCore") uint32_t mapped_core_module(void) { return wasm_mapped_core(binary, MAX_OUTPUT); }
API("mappedStrings") uint32_t mapped_string_module(void) { return wasm_mapped_strings(binary, MAX_OUTPUT); }
