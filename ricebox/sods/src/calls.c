#include "wasm.h"

/* Direct CALL continuations are known before Wasm emission. Sort just those
   keys, without inspecting instruction bytes again. The admitted image spans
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

void wasm_push(Writer *w, const Insn *x, uint64_t immediate) {
    stack_address(w, 1);
    if (x->op == PUSH_REG)
        op_index(w, GET, x->dst); /* PUSH RSP stores its pre-decrement value. */
    else
        i64(w, immediate);
    byte(w, 0x37); /* i64.store */
    uleb(w, 3);
    uleb(w, 0);
    op_index(w, LOCAL_GET, 0);
    op_index(w, SET, 4);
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

void wasm_ret(Writer *w, unsigned pop_bytes, unsigned return_to) {
    stack_load(w);
    i32(w, pop_bytes);
    tail(w, return_to);
}

/* The guest-supplied address is the only authority for RET. Each match is
   exact across 64 bits, including when guest code rewrites a saved return.
   Unsupported targets reject before consuming that stack entry. */
static void return_lookup(Writer *w, const Node *nodes, uint16_t id) {
    if (!id) {
        byte(w, 0x00);
        return;
    }
    const Node *n = &nodes[id - 1];
    if (n->left && n->right) {
        op_index(w, LOCAL_GET, 0);
        i64(w, n->pc);
        byte(w, I64_LTU);
        begin_if(w);
        return_lookup(w, nodes, n->left);
        byte(w, END);
    }
    op_index(w, LOCAL_GET, 0);
    i64(w, n->pc);
    byte(w, I64_EQ);
    begin_if(w);
    op_index(w, GET, 4);
    op_index(w, LOCAL_GET, 1);
    byte(w, I64_FROM_BOOL); /* extend the unsigned pop size */
    byte(w, I64_ADD);
    op_index(w, SET, 4);
    tail(w, n->function);
    byte(w, END);
    return_lookup(w, nodes, n->right ? n->right : n->left);
}

void wasm_returns_body(Writer *w, const Node *nodes, uint16_t returns) {
    uint32_t body = begin(w);
    uleb(w, 0);
    return_lookup(w, nodes, returns);
    byte(w, END);
    close_size(w, body);
}
