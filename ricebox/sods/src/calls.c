#include "wasm.h"

/* The loader supplies only the callable block heads/continuations needed by
   this image. Sort those keys without inspecting bytes again. The image spans
   at most 24 bits; each of three stable byte passes relinks each entry once. */
_Static_assert(MAX_IMAGE <= (1u << 24), "return sorting covers the admitted address range");
static uint16_t ordered(Node *nodes, uint16_t first, uint64_t base) {
    for (unsigned shift = 0; shift < 24; shift += 8) {
        uint16_t heads[256], tails[256];
        for (unsigned b = 0; b < 256; ++b)
            heads[b] = 0;
        while (first) {
            Node *n = &nodes[first - 1];
            unsigned b = ((n->pc - base) >> shift) & 255;
            if (!heads[b])
                heads[b] = first;
            else
                nodes[tails[b] - 1].right = first;
            tails[b] = first;
            first = n->right;
        }
        uint16_t last = 0;
        for (unsigned b = 0; b < 256; ++b) {
            if (!heads[b])
                continue;
            if (last)
                nodes[last - 1].right = heads[b];
            else
                first = heads[b];
            last = tails[b];
        }
        nodes[last - 1].right = 0;
    }
    return first;
}

/* Consume the in-order list exactly once and reuse its links. A lookup
   visits at most floor(log2(count))+1 nodes; RSP is never a host stack. */
static uint16_t balance(Node *nodes, uint16_t *first, unsigned count) {
    if (!count)
        return 0;
    unsigned half = count / 2;
    uint16_t left = balance(nodes, first, half);
    uint16_t id = *first;
    Node *n = &nodes[id - 1];
    *first = n->right;
    n->left = left;
    n->right = balance(nodes, first, count - half - 1);
    return id;
}

uint16_t return_tree(Node *nodes, uint16_t first, unsigned count, uint64_t base) {
    if (count < 2) {
        if (first)
            nodes[first - 1].left = 0; /* Release its temporary discovery predecessor. */
        return first;
    }
    first = ordered(nodes, first, base);
    return balance(nodes, &first, count);
}

static void stack_address(Writer *w, int push) {
    op_index(w, GET, 4); /* RSP */
    if (push) {
        i64(w, 8);
        byte(w, I64_SUB);
        op_index(w, 0x22, 0); /* local.tee candidate RSP; commit only after the store */
    }
    i64(w, 8);
    i32(w, push ? 2 : 4);
    op_index(w, 0x10, ADDRESS);
}

static void stack_load(Writer *w) {
    stack_address(w, 0);
    byte(w, 0x29); /* i64.load */
    uleb(w, 3);
    uleb(w, 0);
}

static void write_push_slot(Writer *w, const Insn *x, uint64_t immediate) {
    stack_address(w, 1);
    if (x->op == PUSH_REG)
        op_index(w, GET, x->dst); /* PUSH RSP stores its pre-decrement value. */
    else if (x->op == PUSH_FLAGS) {
        op_index(w, GET, 16);
        i64(w, ~(UINT64_C(1) << 16 | UINT64_C(1) << 17)); /* RF and VM are cleared in the pushed copy. */
        byte(w, I64_AND);
    } else
        i64(w, immediate);
    byte(w, 0x37); /* i64.store */
    uleb(w, 3);
    uleb(w, 0);
}

static void commit_push(Writer *w) {
    op_index(w, LOCAL_GET, 0);
    op_index(w, SET, 4);
}

void wasm_push(Writer *w, const Insn *x, uint64_t immediate) {
    write_push_slot(w, x, immediate);
    commit_push(w);
}

void wasm_pop(Writer *w, unsigned dst) {
    stack_load(w);
    if (dst != 4) {
        op_index(w, GET, 4);
        i64(w, 8);
        byte(w, I64_ADD);
        op_index(w, SET, 4);
    } /* POP RSP leaves the value loaded from the old RSP. */
    op_index(w, SET, dst);
}

/* Two guest memory operands, in architectural order. Capture the whole
   source before either a possibly overlapping store or an RSP update.
   A faulting store leaves the old RSP and every destination byte intact. */
void wasm_stack_memory(Writer *w, const Elf *e, const Insn *x, uint64_t next) {
    if (x->op == PUSH_MEM) {
        if (!wasm_operand_offset(w, e, x, next, 8, 4)) return;
        wasm_scalar_mem(w, 3, 0);
        op_index(w, LOCAL_SET, 1);
        stack_address(w, 1); /* implicit SS:RSP, independent of an explicit FS */
        op_index(w, LOCAL_GET, 1);
        wasm_scalar_mem(w, 3, 1);
        commit_push(w);
    } else {
        stack_load(w);
        op_index(w, LOCAL_SET, 1);
        if (!wasm_pop_destination(w, e, x, next)) return;
        op_index(w, LOCAL_GET, 1);
        wasm_scalar_mem(w, 3, 1);
        op_index(w, GET, 4); i64(w, 8); byte(w, I64_ADD); op_index(w, SET, 4);
    }
}

void wasm_ret(Writer *w, unsigned pop_bytes, unsigned return_to) {
    stack_load(w);
    i32(w, pop_bytes);
    tail(w, return_to);
}

/* Model the separately observable target read, return-slot store, RSP commit,
   and target fetch. On the tested Intel system a noncanonical target leaves the
   return word in memory with the original RSP. RSP-relative operands use old RSP. */
void wasm_indirect_transfer(Writer *w, const Elf *e, const Insn *x, uint64_t next, unsigned target_fn) {
    if (x->src == MEM_OPERAND) {
        if (!wasm_operand_offset(w, e, x, next, 8, 4)) return;
        wasm_scalar_mem(w, 3, 0);
    } else op_index(w, GET, x->src);
    op_index(w, LOCAL_SET, 1);
    const int is_call = x->op == CALL_INDIRECT;
    if (is_call) write_push_slot(w, x, next); /* May fault before target validation. */
    op_index(w, LOCAL_GET, 1);
    i64(w, UINT64_C(1) << 47); byte(w, I64_ADD);
    i64(w, UINT64_C(1) << 48); byte(w, I64_GEU);
    begin_if(w); byte(w, 0); byte(w, END);
    if (is_call) commit_push(w); /* JMP neither reads nor writes the guest stack. */
    op_index(w, LOCAL_GET, 1);
    i32(w, 0); /* JMP never pushes; CALL already pushed. Only RET requests a pop. */
    tail(w, target_fn);
}

/* A RET must pop once, only after a recognized continuation. An initial
   AFTER_CALL needs no marker. A plain initial block may also become a
   continuation when this process links a cold CALL: in that case local 3
   contains its verified process-local marker, not merely image metadata. */
enum PopProof { KNOWN_CONTINUATION, LOCAL_CALLER };
static void apply_pop(Writer *w, enum PopProof proof) {
    op_index(w, LOCAL_GET, 1);
    begin_if(w);
    if (proof == LOCAL_CALLER) {
        op_index(w, LOCAL_GET, 3); byte(w, 0x45);
        begin_if(w); byte(w, 0); byte(w, END);
    }
    op_index(w, GET, 4);
    op_index(w, LOCAL_GET, 1); byte(w, I64_FROM_BOOL); byte(w, I64_ADD);
    op_index(w, SET, 4);
    byte(w, END);
}

/* Target has already passed the immutable executable-range check. */
static void suspend_at(Writer *w,unsigned cold_pc) {
    op_index(w,LOCAL_GET,0); op_index(w,SET,cold_pc);
    i32(w,UINT32_MAX-1); byte(w,RETURN);
}
static void match_entry(Writer *w, const Node *n, unsigned cold_pc) {
    op_index(w, LOCAL_GET, 0); i64(w, n->pc); byte(w, I64_EQ);
    begin_if(w);
    /* Only the dynamic module includes plain heads in its return tree. */
    apply_pop(w, n->leader & AFTER_CALL ? KNOWN_CONTINUATION : LOCAL_CALLER);
    if (n->function==FRONTIER_RETURN) suspend_at(w,cold_pc);
    else tail(w, n->function);
    byte(w, END);
}

/* Fall through on a miss. Each lookup follows exactly one arm at every
   level; no per-leaf memory check or per-instruction dispatch is emitted. */
static void lookup(Writer *w, const Node *nodes, uint16_t id, unsigned cold_pc) {
    if (!id) return;
    const Node *n = &nodes[id - 1];
    if (n->left && n->right) {
        op_index(w, LOCAL_GET, 0); i64(w, n->pc); byte(w, I64_LTU);
        begin_if(w);
        lookup(w, nodes, n->left,cold_pc);
        byte(w, 0x05); /* else */
        match_entry(w, n,cold_pc);
        lookup(w, nodes, n->right,cold_pc);
        byte(w, END);
    } else {
        match_entry(w, n,cold_pc);
        lookup(w, nodes, n->right ? n->right : n->left,cold_pc);
    }
}

/* Resolver inputs are target PC (local 0) and RET pop size, or zero (1).
   Local 2 is the code slot; local 3 is a verified local RET marker or zero. */
static void dynamic_hit(Writer *w, unsigned active_slot) {
    i32(w, 0); op_index(w, 0x25, 0); byte(w, 0xd1); /* table[0] is the pure-Wasm PC index. */
    begin_if(w);
    i32(w, UINT32_MAX); op_index(w, LOCAL_SET, 2); /* Closed raw module or before the first link. */
    byte(w, 0x05);
    op_index(w, LOCAL_GET, 0); op_index(w, LOCAL_GET, 1);
    i32(w, 0); op_index(w, 0x11, 4); uleb(w, 0); /* lookup(pc, pop) -> slot */
    op_index(w, LOCAL_SET, 2);
    op_index(w, LOCAL_GET, 2); i32(w, UINT32_MAX); byte(w, 0x46);
    begin_if(w); byte(w, 0); byte(w, END); /* Non-continuation RET. */
    op_index(w, LOCAL_GET, 1);
    begin_if(w); /* A RET marker denotes a CALL site linked in this same process. */
    op_index(w, LOCAL_GET, 2); i32(w, 16); byte(w, 0x76); op_index(w, 0x22, 3); /* i32.shr_u; tee */
    begin_if(w);
    op_index(w, LOCAL_GET, 3); byte(w, 0xfc); uleb(w, 16); uleb(w, 0); byte(w, 0x4f);
    begin_if(w); byte(w, 0); byte(w, END); /* No slot in this process. */
    op_index(w, LOCAL_GET, 3); op_index(w, 0x25, 0); byte(w, 0xd1);
    begin_if(w); byte(w, 0); byte(w, END); /* Allocated hole, but the caller is absent. */
    op_index(w, LOCAL_GET, 2); i32(w, UINT16_MAX); byte(w, 0x71); op_index(w, LOCAL_SET, 2);
    byte(w, END); byte(w, END);
    op_index(w, LOCAL_GET, 2);
    begin_if(w);
    op_index(w, LOCAL_GET, 2);
    byte(w, 0xfc); uleb(w, 16); uleb(w, 0); /* table.size */ byte(w, 0x49);
    begin_if(w);
    op_index(w, LOCAL_GET, 2); op_index(w, 0x25, 0); byte(w, 0xd1); byte(w, 0x45);
    begin_if(w); /* This process has instantiated the image's compiled fragment. */
    apply_pop(w, KNOWN_CONTINUATION);
    op_index(w, LOCAL_GET, 2); op_index(w, SET, active_slot);
    op_index(w, LOCAL_GET, 2); op_index(w, 0x13, 1); uleb(w, 0); /* return_call_indirect ()->i32 */
    byte(w, END); byte(w, END); byte(w, END); byte(w, END);
}

void wasm_returns_body(Writer *w, const Node *nodes, uint16_t returns, int indirect, unsigned cold_pc) {
    uint32_t body = begin(w);
    if (indirect) {
        uleb(w, 1); uleb(w, 2); byte(w, W_I32);
        dynamic_hit(w, cold_pc+1); /* A dynamic warm hit does not search the static entry tree. */
    } else uleb(w, 0);
    lookup(w, nodes, returns,cold_pc);
    if (indirect) {
        op_index(w, LOCAL_GET, 1);
        begin_if(w);
        op_index(w, LOCAL_GET, 2); i32(w, UINT32_MAX); byte(w, 0x46);
        begin_if(w); byte(w, 0); byte(w, END); /* Unknown RET must not pop. */
        apply_pop(w, KNOWN_CONTINUATION); /* Newly compiled continuation will resume after this one pop. */
        byte(w, END);
        op_index(w, LOCAL_GET, 0); i64(w, 1); i32(w, 1);
        op_index(w, 0x10, ADDRESS); /* Fetch permission, not read permission. */
        i32(w, UINT32_MAX); byte(w, 0x46);
        begin_if(w); byte(w, 0); byte(w, END); /* Fault, not a request to the host. */
        suspend_at(w,cold_pc);
    }
    byte(w, 0); byte(w, END);
    close_size(w, body);
}
