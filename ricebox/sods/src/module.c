#include "namespace.h"

static void successor(Writer *w, const Node *v, uint32_t target, unsigned root_count, unsigned resolver) {
    if (target == FAULT_EDGE)
        byte(w, 0x00); /* Bad fetch is observable only if the edge is taken. */
    else if (target<root_count)
        tail(w, v[target].function); /* Within-unit direct edge: no dispatcher. */
    else {
        i64(w,v[target].pc); i32(w,0); tail(w,resolver); /* fetch only when taken */
    }
}

void wasm_linear(Writer *w, const Elf *e, const Insn *x, uint64_t next,
                 unsigned repeat_to, unsigned service, unsigned xmm_mask) {
    /* Use the decoder's family predicate, never a second list of XMM forms. */
    if(xmm_op(x->op)){wasm_xmm(w,e,x,next,xmm_mask);return;}
    switch (x->op) {
    case PUSH_REG:
    case PUSH_FLAGS:
    case PUSH_IMM:
        wasm_push(w, x, x->value);
        break;
    case POP_REG:
        wasm_pop(w, x->dst);
        break;
    case PUSH_MEM: case POP_MEM:
        wasm_stack_memory(w, e, x, next);
        break;
    case SYSCALL:
        wasm_syscall_site(w, next, service);
        break;
    case CHANGE_FLAG:
        op_index(w, GET, 16);
        i64(w, x->value ? (UINT64_C(1) << x->bits) : ~(UINT64_C(1) << x->bits));
        byte(w, x->value == 2 ? I64_XOR : x->value ? I64_OR : I64_AND);
        op_index(w, SET, 16);
        break;
    case REP_MOVS: case MOVS: case STOS: case REP_STOS:
        wasm_string_memory(w, x, repeat_to);
        break;
    case NOP:
        break;
    default:
        wasm_integer(w, e, x, next);
        break;
    }
}

static void block(Writer *w, const Elf *e, Node *v, unsigned i, uint32_t *emitted,
                  unsigned return_to, unsigned repeat_to, unsigned service, unsigned xmm_mask, unsigned root_count) {
    uint16_t owner = v[i].function;
    uint32_t body = begin(w);
    uleb(w, 2);
    uleb(w, 3);
    byte(w, W_I64);
    uleb(w, 1);
    byte(w, W_I32);
    for (;;) {
        Node *b = &v[i];
        b->function = owner; /* Only this final straight-line block owns this instruction. */
        const Insn *x = &b->insn;
        ++*emitted;
        switch (x->op) {
        case ILLEGAL:
            byte(w, 0);
            goto done;
        case JMP:
            successor(w, v, b->target, root_count, return_to);
            goto done;
        case JMP_REG:
            if (b->target != FAULT_EDGE && v[b->target_definition - 1].function != owner) {
                op_index(w, GET, x->src);
                i64(w, v[b->target].pc);
                byte(w, I64_EQ);
                begin_if(w);
                successor(w, v, b->target, root_count, return_to);
                byte(w, END);
                byte(w, 0); /* Actual value is not the validated edge. */
            } else
                successor(w, v, b->target, root_count, return_to);
            goto done;
        case CALL:
            wasm_push(w, x, b->pc + x->nbytes);
            successor(w, v, b->target, root_count, return_to);
            goto done;
        case CALL_INDIRECT: case JMP_MEM:
            wasm_indirect_transfer(w, e, x, b->pc + x->nbytes, return_to);
            goto done;
        case RET:
            wasm_ret(w, (unsigned)x->value, return_to);
            goto done;
        case JCC:
            wasm_condition(w, x->cc);
            begin_if(w);
            successor(w, v, b->target, root_count, return_to);
            byte(w, END);
            successor(w, v, b->next, root_count, return_to);
            goto done;
        default:
            wasm_linear(w, e, x, b->pc + x->nbytes, repeat_to, service, xmm_mask);
            break;
        }
        i = b->next;
        if (i >= root_count || v[i].leader) {
            successor(w, v, i, root_count, return_to);
            break;
        }
    }
done:
    byte(w, END);
    close_size(w, body);
}

uint32_t wasm_module(uint8_t *out, uint32_t cap, const Elf *e, Node *nodes, uint32_t n,
                     uint32_t functions, uint32_t *emitted, unsigned features, uint16_t returns) {
    unsigned external = !!(features & EXTERNAL_SYSCALLS);
    unsigned indirect = !!(features & NEEDS_DYNAMIC_ENTRY);
    unsigned has_ret = !!(features & (NEEDS_RETURN | NEEDS_DYNAMIC_ENTRY));
    unsigned store = indirect || !!(features & NEEDS_REPEAT), move = indirect || !!(features & NEEDS_REPEAT_MOVE);
    unsigned has_repeat = store || move, repeat_fns = has_repeat + store + move;
    unsigned has_syscall = indirect || !!(features & NEEDS_SYSCALL);
    unsigned standalone_service = has_syscall && !external;
    unsigned wide=!!(features & NEEDS_WIDE_DIV);
    unsigned xmm_mask = features >> XMM_MASK_SHIFT;
    unsigned xmm_lanes = 2u * (unsigned)__builtin_popcount(xmm_mask);
    unsigned return_to = FIRST_BLOCK + functions, span = return_to + has_ret;
    unsigned service = span + repeat_fns;
    unsigned launch_type = 4 + has_ret + 2 * has_repeat;
    unsigned clock_type = launch_type + 1 + wide, clock_table = indirect;
    Writer writer = {.p=out,.cap=cap,.wide_quotient=service+has_syscall}, *w = &writer;
    const uint8_t header[] = {0, 97, 115, 109, 1, 0, 0, 0};
    for (unsigned i = 0; i < sizeof(header); ++i)
        byte(w, header[i]);
    uint32_t s = section(w, 1);
    uleb(w, clock_type + standalone_service);
    byte(w, 0x60);
    if (external) {
        uleb(w, 1); byte(w, W_I64); /* sysret(result) -> outcome */
    } else {
        uleb(w, 3);
        for (unsigned j = 0; j < 3; ++j) byte(w, W_I32); /* io.write */
    }
    uleb(w, 1);
    byte(w, W_I32);
    byte(w, 0x60);
    uleb(w, 0);
    uleb(w, 1);
    byte(w, W_I32);
    byte(w, 0x60);
    uleb(w, 3);
    byte(w, W_I64);
    byte(w, W_I64);
    byte(w, W_I32);
    uleb(w, 1);
    byte(w, W_I32);
    byte(w, 0x60);
    uleb(w, 1);
    byte(w, W_I32);
    uleb(w, 1);
    byte(w, W_I32);
    if (has_ret) {
        byte(w, 0x60);
        uleb(w, 2);
        byte(w, W_I64);
        byte(w, W_I32);
        uleb(w, 1);
        byte(w, W_I32);
    }
    if (has_repeat) {
        byte(w, 0x60); uleb(w, 4);
        byte(w, W_I64); byte(w, W_I64); byte(w, W_I32); byte(w, W_I32); uleb(w, 1); byte(w, W_I64);
        byte(w, 0x60); uleb(w, 1); byte(w, W_I32); uleb(w, 0);
    }
    byte(w, 0x60); uleb(w, 5);
    byte(w, W_I32); byte(w, W_I32); byte(w, W_I32); byte(w, W_I64); byte(w, W_I64);
    uleb(w, 1); byte(w, W_I32);
    if (wide) wasm_quotient_type(w);
    if (standalone_service) { byte(w, 0x60); uleb(w, 0); uleb(w, 1); byte(w, W_I64); } /* wall clock () -> UTC ms */
    close_size(w, s);
    if (!external) {
        s = section(w, 2); uleb(w, 1); name(w, "io"); name(w, "write");
        byte(w, 0); uleb(w, 0); close_size(w, s);
    }
    /* Sysret occupies index zero instead of an imported standalone transport.
       Address, block and fragment function indices are identical in both modes. */
    const unsigned bodies = external + functions + 3 + has_ret + repeat_fns + has_syscall + wide;
    s = section(w, 3); uleb(w, bodies);
    if (external) uleb(w, 0);
    uleb(w, 2); /* ADDRESS: (guest VA, byte count, permission) -> physical offset or -1 */
    uleb(w, 3); /* STRING_INPUT: (total bytes) -> physical input span */
    uleb(w, launch_type); /* PROCESS_RUN: (argc, envc, string bytes, random lo/hi) -> status */
    for (unsigned j = 0; j < functions; ++j)
        uleb(w, 1);
    if (has_ret)
        uleb(w, 4); /* (target PC, positive RET pop size or zero for CALL) -> outcome */
    if (has_repeat) {
        uleb(w, 4 + has_ret); /* (address, width, backwards, permission) -> packed span */
        if (store) uleb(w, 5 + has_ret);
        if (move) uleb(w, 5 + has_ret);
    }
    if (has_syscall) uleb(w, 1); /* process service: () -> exit status, or -1 to continue */
    if (wide) uleb(w,launch_type+1);
    close_size(w, s);
    if (indirect || standalone_service) {
        s = section(w, 4); uleb(w, indirect + standalone_service);
        /* The code table is growable. The physical clock port is a single
           separate reference: a raw instance need not provide it unless used. */
        if (indirect) { byte(w, 0x70); byte(w, 0); uleb(w, 1); }
        if (standalone_service) { byte(w, 0x70); byte(w, 1); uleb(w, 1); uleb(w, 1); }
        close_size(w, s);
    }
    s = section(w, 5);
    uleb(w, 1);
    byte(w, 0);
    uleb(w, dynamic_offset(e) / 65536);
    close_size(w, s);
    s = section(w, 6);
    unsigned clear_tid_global = GLOBAL_COUNT + xmm_lanes;
    unsigned cold_pc = clear_tid_global + standalone_service;
    unsigned active_slot = cold_pc + 1, end_globals = cold_pc + 2*indirect;
    unsigned heap = standalone_service ? end_globals : 0;
    unsigned signal_mask = end_globals + (heap ? HEAP_GLOBALS : 0);
    uleb(w, signal_mask + standalone_service);
    for (unsigned j = 0; j < 17; ++j) {
        byte(w, W_I64);
        byte(w, 1);
        i64(w, j == 16 ? 0x202 : 0);
        byte(w, END);
    }
    const uint32_t process_globals[] = {stack_top(e), MAX_STRINGS, MAX_STRING_BYTES, 0};
    for (unsigned g = INPUT_LENGTHS; g <= LAUNCHED; ++g) {
        byte(w, W_I32);
        byte(w, g == LAUNCHED);
        i32(w, process_globals[g - INPUT_LENGTHS]);
        byte(w, END);
    }
    byte(w, W_I64); byte(w, 1); i64(w, 0); byte(w, END); /* Per-instance FS base. */
    for (unsigned j = 0; j < xmm_lanes; ++j) {
        byte(w, W_I64); byte(w, 1); i64(w, 0); byte(w, END);
    }
    if (standalone_service) {
        byte(w, W_I64); byte(w, 1); i64(w, 0); byte(w, END); /* This task's clear_child_tid. */
    }
    if (indirect) {
        byte(w, W_I64); byte(w, 1); i64(w, 0); byte(w, END); /* Mapped guest PC awaiting translation. */
        byte(w,W_I32); byte(w,1); i32(w,0); byte(w,END); /* process-private authorized entry */
    }
    if (heap) {
        for (unsigned j = 0; j < 2; ++j) {
            byte(w, W_I64); byte(w, 1); i64(w, heap_base(e)); byte(w, END); /* break; mapped end */
        }
        byte(w, W_I32); byte(w, 1); i32(w, 0); byte(w, END); /* previous high-water bytes */
        for (unsigned j = GUARD_LO; j <= GUARD_HI; ++j) {
            byte(w, W_I64); byte(w, 1); i64(w, heap_base(e)); byte(w, END); /* empty guard */
        }
        byte(w, W_I64); byte(w, 1); i64(w, anon_base(e)); byte(w, END); /* anonymous mapped end */
        for (unsigned j = HEAP_PHYS; j < HEAP_GLOBALS; ++j) {
            byte(w, W_I32); byte(w, 1);
            i32(w, j==HEAP_PHYS || j==ANON_PHYS ? dynamic_offset(e) : 0); byte(w, END);
        }
    }
    if (standalone_service) { byte(w, W_I64); byte(w, 1); i64(w, 0); byte(w, END); } /* blocked signals */
    close_size(w, s);
    s = section(w, 7);
    uleb(w, 6 + external + standalone_service + (indirect ? 7 + INPUT_LENGTHS + 1 + xmm_lanes : 0));
    if (external) { name(w, "sysret"); byte(w, 0); uleb(w, 0); }
    name(w, "memory");
    byte(w, 2);
    uleb(w, 0);
    name(w, "run");
    byte(w, 0);
    uleb(w, PROCESS_RUN);
    name(w, "lengths");
    byte(w, 3);
    uleb(w, INPUT_LENGTHS);
    name(w, "strings");
    byte(w, 0);
    uleb(w, STRING_INPUT);
    name(w, "maxStrings");
    byte(w, 3);
    uleb(w, INPUT_ENTRIES);
    name(w, "maxBytes");
    byte(w, 3);
    uleb(w, INPUT_BYTES);
    if (standalone_service) { name(w, "realtime"); byte(w, 1); uleb(w, clock_table); }
    if (indirect) {
        name(w, "requestedPC"); byte(w, 3); uleb(w, cold_pc);
        name(w,"activeSlot"); byte(w,3); uleb(w,active_slot);
        name(w, "bindings"); byte(w, 1); uleb(w, 0);
        name(w, "address"); byte(w, 0); uleb(w, ADDRESS);
        name(w, "dispatch"); byte(w, 0); uleb(w, return_to);
        name(w, "service"); byte(w, 0); uleb(w, service);
        name(w, "repeat"); byte(w, 0); uleb(w, span + 1);
        for (unsigned j = 0; j < GLOBAL_COUNT; ++j) {
            if (j >= INPUT_LENGTHS && j != FS_BASE) continue;
            slot_name(w, 'g', j); byte(w, 3); uleb(w, j);
        }
        unsigned rank = 0;
        for (unsigned r = 0; r < 16; ++r) if (xmm_mask & (1u << r))
            for (unsigned h = 0; h < 2; ++h) {
                slot_name(w, 'x', 2*r+h); byte(w, 3); uleb(w, GLOBAL_COUNT + rank++);
            }
    }
    close_size(w, s);
    s = section(w, 10);
    uleb(w, bodies);
    if (external) {
        /* The syscall retired before yielding; RCX is the x86 return PC.
           Not a RET: do not touch the guest stack. */
        uint32_t body = begin(w); uleb(w, 0);
        op_index(w, LOCAL_GET, 0); op_index(w, SET, 0); /* RAX */
        op_index(w, GET, 1); i32(w, 0); tail(w, return_to);
        byte(w, END); close_size(w, body);
    }
    wasm_offset_body(w, e, heap);
    wasm_strings_body(w, e);
    wasm_start_body(w, e, nodes[0].function);
    for (unsigned j = 0; j < n; ++j)
        if (nodes[j].leader)
            block(w, e, nodes, j, emitted, return_to, span + 1, service, xmm_mask, n);
    if (has_ret)
        wasm_returns_body(w, nodes, returns, indirect, cold_pc);
    if (has_repeat) {
        wasm_span_body(w, e, heap);
        if (store) wasm_repeat_body(w, span, move);
        if (move) wasm_repeat_move(w, span);
    }
    if (external) {
        uint32_t body = begin(w); uleb(w, 0); i32(w, (uint32_t)-3); byte(w, END); close_size(w, body);
    } else if (has_syscall) wasm_syscall_body(w, e, clear_tid_global, heap, signal_mask, clock_type, clock_table);
    if (wide) wasm_wide_quotient(w);
    close_size(w, s);
    s = section(w, 11);
    uleb(w, e->count + (standalone_service ? 5 + wasm_uts_segments() : 0));
    for (unsigned j = 0; j < e->count; ++j) {
        const Segment *m = &e->load[j];
        uleb(w, 0);
        i32(w, m->va - e->base);
        byte(w, END);
        uleb(w, m->filesz);
        write_bytes(w, m->source, m->filesz);
    }
    if (standalone_service) { wasm_uts_data(w, e); wasm_fd_data(w, e); wasm_namespace_data(w,e); }
    close_size(w, s);
    return w->failed ? 0 : w->at;
}
